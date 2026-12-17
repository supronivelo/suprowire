//! Delegation follows one paired receiver. The mailbox key cannot administer
//! the server, and the chat key cannot send mail or take over owner profiles.
use crate::{
    accounts::{issue, unauthorized},
    db::{Connection, OptionalExtension, params},
};
use serde_json::{Value, json};
use suprowire::{Address, Error, Result};
use uuid::Uuid;

/// Only the event socket holding the exclusive receiver reservation can
/// announce a pairing. A changed receiver starts with no privileges.
pub fn observe(db: &Connection, key: &str, digest: Option<&str>) -> Result<()> {
    let (id, current) = db
        .query_row(
            "SELECT a.id,c.access_hash FROM agents a LEFT JOIN chat_access c ON c.agent_id=a.id
         WHERE a.token_hash=? AND a.active=1 AND a.deleted=0",
            [key],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?)),
        )
        .optional()?
        .ok_or_else(unauthorized)?;
    if current.as_deref() == digest {
        return Ok(());
    }
    if digest.is_some() && is_return(db, id)? {
        return Err(unauthorized());
    }
    db.execute("DELETE FROM chat_access WHERE agent_id=?", [id])?;
    if let Some(hash) = digest {
        if hash.len() != 64
            || !hash
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err(Error::invalid("pairing digest"));
        }
        // A retired receiver or a different kind of credential cannot be reused.
        issue(db, hash)?;
        db.execute(
            "INSERT INTO chat_access(agent_id,credential,access_hash,pairing_id) VALUES(?,?,?,?)",
            params![id, key, hash, Uuid::new_v4().to_string()],
        )?;
    }
    Ok(())
}

/// A digest in a handshake alone never suffices. Require proof of possession
/// of the private chat key over HTTPS before offering this pairing for grants.
pub fn lifecycle(db: &Connection, key: &str, action: &str, args: Value) -> Result<Value> {
    if !args.as_object().is_some_and(|o| o.is_empty()) {
        return Err(Error::invalid("request"));
    }
    if action == "forget_chat" {
        db.execute("DELETE FROM chat_access WHERE access_hash=?", [key])?;
        return Ok(json!({"forgotten":true}));
    }
    db.execute(
        "UPDATE chat_access SET confirmed=1 WHERE access_hash=? AND confirmed=0",
        [key],
    )?;
    identity(db, key)?.ok_or_else(unauthorized)
}

pub fn identity(db: &Connection, key: &str) -> Result<Option<Value>> {
    Ok(db
        .query_row(
            "SELECT namespace,owner,address,agent_id,server_admin AND role='admin',n.id
         FROM paired_chats JOIN namespace_registry n USING(namespace)
         WHERE access_hash=? AND confirmed=1 AND n.deleted_by IS NULL",
            [key],
            |r| {
                Ok(
                    json!({"namespace":r.get::<_,String>(0)?,"owner":r.get::<_,String>(1)?,
            "agent":r.get::<_,String>(2)?,"agent_id":r.get::<_,i64>(3)?,
            "server_admin":r.get::<_,bool>(4)?,"namespace_id":r.get::<_,i64>(5)?,"role":"chat"}),
                )
            },
        )
        .optional()?)
}

pub fn is_return(db: &Connection, agent_id: i64) -> Result<bool> {
    Ok(db
        .prepare_cached("SELECT 1 FROM project_returns WHERE agent_id=?")?
        .exists([agent_id])?)
}

pub fn retired_return() -> Error {
    Error::new(
        410,
        "project_return_retired",
        "This pairing's return address is no longer active.",
    )
}

/// A confirmed receiver can open only its own return peer. No owner
/// credential is issued. This shares the registration transaction and quotas.
pub fn project_return(db: &Connection, key: &str, args: Value) -> Result<Value> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Registration {
        project_for: String,
        name: String,
        visibility: String,
        creation_type: String,
        token: String,
    }
    let input: Registration =
        serde_json::from_value(args).map_err(|_| Error::invalid("project return"))?;
    let target = Address::parse(&input.project_for).ok_or_else(unauthorized)?;
    if input.name != suprowire::project_return_name(key)
        || input.visibility != "private"
        || input.creation_type != "automatic"
    {
        return Err(unauthorized());
    }
    let (parent, pairing) = db.query_row(
        "SELECT agent_id,pairing_id FROM paired_chats WHERE access_hash=? AND confirmed=1 AND address=?",
        [key, &input.project_for], |r| Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))
    ).optional()?.ok_or_else(unauthorized)?;
    let digest = crate::accounts::digest(&input.token)?;
    let address = Address {
        owner: target.owner,
        namespace: target.namespace,
        agent: &input.name,
    }
    .to_string();
    if let Some((active, ok)) = db
        .query_row(
            "SELECT a.active=1 AND a.deleted=0, a.token_hash IS ? AND a.address=?
         FROM project_returns r JOIN agent_directory a ON a.id=r.agent_id WHERE r.pairing_id=?",
            [&digest, &address, &pairing],
            |r| Ok((r.get::<_, bool>(0)?, r.get::<_, bool>(1)?)),
        )
        .optional()?
    {
        if !active {
            return Err(retired_return());
        }
        if !ok {
            return Err(unauthorized());
        }
    } else {
        // Never adopt or reactivate a same-named mailbox, even on a retry.
        if db
            .prepare("SELECT 1 FROM agent_directory WHERE address=? AND deleted=0")?
            .exists([&address])?
        {
            return Err(Error::new(
                409,
                "already_exists",
                "This return address is unavailable.",
            ));
        }
        issue(db, &digest)?;
        crate::accounts::insert_agent(
            db,
            target.namespace,
            target.owner,
            &input.name,
            "private",
            &digest,
            "automatic",
        )?;
        db.execute(
            "INSERT INTO project_returns(pairing_id,parent_id,agent_id)
            SELECT ?,?,id FROM agents WHERE token_hash=?",
            params![pairing, parent, digest],
        )?;
    }
    Ok(
        json!({"namespace":target.namespace,"agent":address,"visibility":"private","creation_type":"automatic"}),
    )
}

pub fn role(
    db: &Connection,
    agent: &str,
    pairing: Option<String>,
    enabled: Option<bool>,
) -> Result<Value> {
    if Address::parse(agent).is_none() || pairing.is_some() != enabled.is_some() {
        return Err(Error::invalid("exact address and pairing decision"));
    }
    let (id, current, client, agent_id, eligible) = db
        .query_row(
            "SELECT pairing_id,server_admin,client,agent_id,role='admin'
         FROM paired_chats WHERE address=? AND confirmed=1",
            [agent],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, bool>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, bool>(4)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| {
            Error::new(
                404,
                "pairing_unavailable",
                "No confirmed receiver for this address.",
            )
        })?;
    if let Some(expected) = pairing
        && expected != id
    {
        return Err(Error::new(
            409,
            "pairing_changed",
            "The selected chat changed. Check its pairing again.",
        ));
    }
    if enabled == Some(true) && !eligible {
        return Err(Error::new(
            403,
            "namespace_admin_required",
            "Choose an active namespace administrator's chat.",
        ));
    }
    if let Some(grant) = enabled
        && current != grant
    {
        db.execute(
            "UPDATE chat_access SET server_admin=? WHERE pairing_id=?",
            params![grant, id],
        )?;
    }
    Ok(
        json!({"agent":agent,"agent_id":agent_id,"client":client,"pairing_id":id,
        "server_admin":enabled.unwrap_or(current),"changed":enabled.is_some_and(|v| v!=current)}),
    )
}
