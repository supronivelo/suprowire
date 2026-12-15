//! A desktop picker explicitly selects a main pairing. Keep session IDs,
//! project roots and owner credentials inside the client. Never inherit the
//! terminal's current chat or make a reply-only address a selectable source.
use super::{Binding, bad_response, db, profile, unique_origin, work, wrong_identity};
use crate::{Message, mcp, workspace};
use clap::{Args, Subcommand};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::{collections::HashSet, path::PathBuf};
use suprowire::{Address, Error, Result, canonical_id};

#[derive(Args)]
pub struct Desktop {
    /// Local generation UUID of an active main chat.
    generation: String,
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// List this pairing's own remote Cloud contacts. Does not create senders.
    Contacts,
    /// Send to an exact personal Cloud contact via a private reply address.
    Send {
        to: String,
        #[arg(long)]
        from: String,
        #[command(flatten)]
        message: Message,
    },
    /// Check a remote message sent from this pairing's chat.
    Delivery { message_id: String },
}

fn source(generation: &str) -> Result<(Binding, PathBuf)> {
    if !canonical_id(generation) {
        return Err(Error::invalid("pairing generation"));
    }
    let conn = db()?;
    let chat = work::by_generation(&conn, generation)?;
    let root = conn
        .query_row(
            "SELECT project FROM bindings WHERE generation=? AND session IS NOT NULL
         AND state NOT IN ('off','disabled') AND generation NOT IN work_senders",
            [generation],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .ok_or_else(wrong_identity)?;
    if !canonical_id(&chat.session)
        || chat.agent_id.is_none_or(|id| id <= 0)
        || chat.namespace_id.is_none_or(|id| id <= 0)
        || Address::parse(&chat.agent).is_none_or(|a| a.namespace != chat.namespace)
        || unique_origin(&conn, &chat.namespace)?.as_ref() != Some(&chat.origin)
    {
        return Err(wrong_identity());
    }
    chat.client()?;
    Ok((chat, root.into()))
}

fn check_source(chat: &Binding) -> Result<()> {
    let (fresh, _) = source(&chat.generation)?;
    if fresh.agent != chat.agent
        || fresh.session != chat.session
        || fresh.host != chat.host
        || fresh.origin != chat.origin
        || fresh.credential != chat.credential
    {
        return Err(wrong_identity());
    }
    Ok(())
}

async fn contacts(chat: &Binding) -> Result<Value> {
    let mut result = json!({"agent":chat.agent, "namespace":chat.namespace,
        "agent_id":chat.agent_id, "namespace_id":chat.namespace_id,
        "contacts":[], "truncated":false});
    if workspace::tenant(&crate::cutover::endpoint(&chat.origin)).is_err() {
        return Ok(result);
    }
    let account = Address::parse(&chat.agent).ok_or_else(wrong_identity)?;
    let path: Option<String> = db()?
        .query_row(
            "SELECT owner FROM accounts WHERE namespace=? AND origin=? AND username=?
        AND owner IS NOT NULL AND (namespace_id IS NULL OR namespace_id=?)",
            params![
                chat.namespace,
                chat.origin,
                account.owner,
                chat.namespace_id
            ],
            |r| r.get(0),
        )
        .optional()?;
    let Some(path) = path else { return Ok(result) };
    let owner = profile::load(path.as_ref())?;
    if owner.identity() != chat.origin {
        return Err(wrong_identity());
    }
    let data = match owner
        .call("cloud_workspace", json!({"action":"sender_contacts"}))
        .await
    {
        Ok(data) => data,
        // Missing opt-in and servers without the read-only action provide no routes.
        Err(e)
            if matches!(
                (e.status, e.code.as_str()),
                (403, "sender_permission_required" | "sender_owner_required")
                    | (400, "invalid_request")
                    | (404, _)
                    | (403, "hosted_management")
            ) =>
        {
            return Ok(result);
        }
        Err(e) => return Err(e),
    };
    if data["owner"] != account.owner || data["namespace"] != chat.namespace {
        return Err(wrong_identity());
    }
    let rows = data["contacts"]
        .as_array()
        .filter(|v| v.len() <= 512)
        .ok_or_else(bad_response)?;
    let truncated = data["truncated"].as_bool().ok_or_else(bad_response)?;
    let conn = db()?;
    // Match the explicit sender resolver. Never borrow a local namespace
    // assigned to another organization or a different account.
    let blocked = conn
        .prepare(
            "SELECT namespace FROM accounts WHERE origin<>?1 OR username<>?2
         UNION SELECT namespace FROM bindings WHERE origin<>?1",
        )?
        .query_map(params![chat.origin, account.owner], |r| {
            r.get::<_, String>(0)
        })?
        .collect::<rusqlite::Result<HashSet<_>>>()?;
    let mut accepted = Vec::new();
    for row in rows {
        let address = row["agent"]
            .as_str()
            .and_then(Address::parse)
            .ok_or_else(bad_response)?;
        if address.owner != account.owner
            || address.namespace == chat.namespace
            || !matches!(row["state"].as_str(), Some("online" | "offline"))
        {
            return Err(bad_response());
        }
        if blocked.contains(address.namespace) {
            continue;
        }
        accepted.push(json!({"agent":row["agent"],"state":row["state"]}));
    }
    check_source(chat)?;
    result["contacts"] = json!(accepted);
    result["truncated"] = json!(truncated);
    Ok(result)
}

pub async fn run(options: Desktop) -> Result<Value> {
    let (chat, root) = source(&options.generation)?;
    if !matches!(options.action, Action::Contacts) {
        workspace::tenant(&crate::cutover::endpoint(&chat.origin))?;
    }
    let session = Some(chat.session.as_str());
    match options.action {
        Action::Contacts => contacts(&chat).await,
        Action::Send {
            from,
            to,
            mut message,
        } => {
            if from != chat.agent || !message.attachments.is_empty() {
                return Err(Error::invalid("source or attachments"));
            }
            message.read_body(None)?;
            let key = message
                .idempotency_key
                .as_deref()
                .filter(|k| canonical_id(k))
                .ok_or_else(|| Error::invalid("idempotency_key"))?;
            if !contacts(&chat).await?["contacts"]
                .as_array()
                .ok_or_else(bad_response)?
                .iter()
                .any(|c| c["agent"] == to)
            {
                return Err(Error::invalid("remote contact"));
            }
            // Prove the paired agent still exists before using its owner's grant.
            let me = chat.client()?.call("suprowire_identity", json!({})).await?;
            if me["agent"] != from
                || me["agent_id"].as_i64() != chat.agent_id
                || me["namespace_id"].as_i64() != chat.namespace_id
            {
                return Err(wrong_identity());
            }
            let mut args = json!({"from":from,"to":to,"idempotency_key":key});
            let sender =
                work::resolve_at(chat.host, session, "suprowire_send", &mut args, Some(&root))
                    .await?;
            if !work::uses_source(&sender.binding, &chat, Some(&to))? {
                return Err(wrong_identity());
            }
            check_source(&chat)?;
            let client = sender.binding.client()?;
            let mut args = message.payload(&client, Some(&sender)).await?;
            args["to"] = json!(to);
            check_source(&chat)?;
            let result = mcp::send_message(&client, Some(&sender), "suprowire_send", args).await?;
            if result["message"]["sender"] != sender.binding.agent
                || result["message"]["recipient"] != to
            {
                return Err(bad_response());
            }
            Ok(
                json!({"source":from, "message":{"sender":sender.binding.agent,"recipient":to,"id":result["message"]["id"]}}),
            )
        }
        Action::Delivery { message_id } => {
            if !canonical_id(&message_id) {
                return Err(Error::invalid("message ID"));
            }
            let mut args = json!({"message_id":message_id});
            let sender = work::resolve_at(
                chat.host,
                session,
                "suprowire_delivery",
                &mut args,
                Some(&root),
            )
            .await?;
            let to: String = db()?
                .query_row(
                    "SELECT recipient FROM work_sent WHERE generation=? AND mid=?",
                    params![sender.binding.generation, message_id],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or_else(wrong_identity)?;
            if !work::uses_source(&sender.binding, &chat, Some(&to))? {
                return Err(wrong_identity());
            }
            sender
                .binding
                .client()?
                .call("suprowire_delivery", args)
                .await
        }
    }
}
