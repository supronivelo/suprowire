//! A desktop picker explicitly selects a main pairing. Keep session IDs,
//! project roots and owner credentials inside the client. Never inherit the
//! terminal's current chat or make a reply-only address a selectable source.
use super::{Binding, bad_response, db, profile, unique_origin, work, wrong_identity};
use crate::{Message, mcp, workspace};
use clap::{Args, Subcommand};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::{collections::HashSet, path::PathBuf, process::ExitCode};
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
    /// Send directly from this chat to an exact personal Cloud contact.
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

async fn contacts(chat: &Binding, listing: bool) -> Result<Value> {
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
    let owner = if let Some(device) = crate::cloud::device::sender(&chat.origin, &chat.agent)? {
        device
    } else if let Some(path) = path {
        profile::load(path.as_ref())?
    } else {
        return if listing {
            Ok(result)
        } else {
            Err(Error::local(
                "no_owner",
                "Connect the source owner on this computer.",
            ))
        };
    };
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
            if listing
                && matches!(
                    (e.status, e.code.as_str()),
                    (
                        403,
                        "sender_permission_required"
                            | "sender_owner_required"
                            | "device_not_active"
                    ) | (400, "invalid_request")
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
    // A retired helper in another workspace cannot disable this chat.
    let mut accepted = Vec::new();
    for row in rows {
        let address = row["agent"]
            .as_str()
            .and_then(Address::parse)
            .ok_or_else(bad_response)?;
        if address.owner != account.owner || address.namespace == chat.namespace {
            return Err(bad_response());
        }
        if blocked.contains(address.namespace) {
            continue;
        }
        let state = row["state"]
            .as_str()
            .filter(|s| matches!(*s, "online" | "offline"))
            .unwrap_or("unknown");
        let mut contact = json!({"agent":row["agent"],"state":state});
        crate::activity::copy_remote(&mut contact, row);
        accepted.push(contact);
    }
    check_source(chat)?;
    if accepted.len() < rows.len() {
        result["hidden"] = json!(rows.len() - accepted.len());
    }
    result["contacts"] = json!(accepted);
    result["truncated"] = json!(truncated);
    Ok(result)
}

// These exit codes apply only before a desktop message can be submitted.
// A missing or malformed receipt must never be treated as proof of rejection.
fn before_send(code: &str) -> ExitCode {
    ExitCode::from(match code {
        "no_project_sender" | "no_owner" | "sender_inactive" | "wrong_identity" | "wrong_chat" => {
            20
        }
        "quota_exceeded" => 21,
        "read_only" => 22,
        "sender_permission_required"
        | "sender_owner_required"
        | "device_not_active"
        | "unauthorized" => 23,
        "invalid_recipient" => 24,
        "network_error" | "bad_response" | "storage_unavailable" | "io_error" => 26,
        _ => 25,
    })
}

pub async fn run(options: Desktop, failure: &mut ExitCode) -> Result<Value> {
    let mut preparing = matches!(options.action, Action::Send { .. });
    let result = execute(options, &mut preparing).await;
    if let Err(error) = &result {
        // This specific Cloud rejection rolls back the entire send, even
        // if the receiver changed after key lookup. Never infer rejection
        // from an unverified receipt, a timeout or any other post-send error.
        if error.status == 409 && error.code == "recipient_upgrade_required" {
            *failure = ExitCode::from(27);
        } else if preparing {
            *failure = before_send(&error.code);
        }
    }
    result
}

async fn execute(options: Desktop, preparing: &mut bool) -> Result<Value> {
    let (chat, root) = source(&options.generation)?;
    if !matches!(options.action, Action::Contacts) {
        workspace::tenant(&crate::cutover::endpoint(&chat.origin))?;
    }
    let session = Some(chat.session.as_str());
    match options.action {
        Action::Contacts => contacts(&chat, true).await,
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
            if !contacts(&chat, false).await?["contacts"]
                .as_array()
                .ok_or_else(bad_response)?
                .iter()
                .any(|c| c["agent"] == to)
            {
                return Err(Error::local(
                    "invalid_recipient",
                    "Unavailable remote contact.",
                ));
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
            if sender.binding.generation != chat.generation
                && !work::uses_source(&sender.binding, &chat, Some(&to))?
            {
                return Err(wrong_identity());
            }
            check_source(&chat)?;
            let client = sender.binding.client()?;
            let mut args = message.payload(&client, Some(&sender)).await?;
            args["to"] = json!(to);
            check_source(&chat)?;
            *preparing = false;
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
            if sender.binding.generation == chat.generation {
                // A direct send has no work_sent row. The server verifies that
                // this mailbox sent the message. Keep the desktop result scoped
                // to this owner's other workspaces.
                check_source(&chat)?;
                let result = chat.client()?.call("suprowire_delivery", args).await?;
                let source = Address::parse(&chat.agent).ok_or_else(wrong_identity)?;
                if result["message_id"] != message_id
                    || result["recipient"]
                        .as_str()
                        .and_then(Address::parse)
                        .is_none_or(|a| a.owner != source.owner || a.namespace == source.namespace)
                {
                    return Err(wrong_identity());
                }
                return Ok(result);
            }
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
