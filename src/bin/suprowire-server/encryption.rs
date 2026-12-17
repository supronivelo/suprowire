//! The server routes opaque envelopes. Only the endpoints authenticate and open them.
use super::{
    Agent, Connection, OptionalExtension, Value, json, messages, missing, params, reply_to,
    resolve_recipient,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use suprowire::{Error, Result, attachment};

fn changed() -> Error {
    Error::new(409, "key_changed", "Check the current encryption keys.")
}

pub(super) fn required() -> Error {
    Error::new(
        409,
        "encryption_required",
        "Use an encrypted message and files.",
    )
}

fn current(db: &Connection, agent: i64) -> Result<Option<String>> {
    Ok(db
        .query_row(
            "SELECT k.public_key FROM agent_public_keys k JOIN agents a
             ON a.id=k.agent_id AND a.token_hash=k.credential WHERE k.agent_id=?",
            [agent],
            |row| row.get(0),
        )
        .optional()?)
}

pub(super) fn publish(db: &Connection, agent: i64, key: Option<&str>) -> Result<()> {
    let Some(key) = key else { return Ok(()) };
    if key.len() != 4267
        || !URL_SAFE_NO_PAD
            .decode(key)
            .is_ok_and(|bytes| bytes.len() == 3200 && bytes.iter().any(|b| *b != 0))
    {
        return Err(Error::invalid("public_key"));
    }
    // Authentication, registration and any peer lookup share one transaction.
    if let Some(known) = current(db, agent)? {
        return if known == key { Ok(()) } else { Err(changed()) };
    }
    db.execute(
        "INSERT INTO agent_public_keys(agent_id,credential,public_key)
         SELECT id,token_hash,? FROM agents WHERE id=?
         ON CONFLICT(agent_id) DO UPDATE SET credential=excluded.credential,public_key=excluded.public_key",
        params![key, agent],
    )?;
    Ok(())
}

pub(super) fn lookup(
    db: &Connection,
    a: &Agent,
    to: Option<&str>,
    tid: Option<&str>,
    file: Option<&str>,
    sent: Option<&str>,
) -> Result<Value> {
    let mut result = json!({"agent_id":a.id,"agent":a.address,"public_key":current(db, a.id)?});
    let peer = match (to, tid, file, sent) {
        (None, None, None, None) => return Ok(result),
        (Some(to), None, None, None) if suprowire::recipient(to) => {
            resolve_recipient(db, a, to, None)?
        }
        (None, Some(tid), None, None) => {
            resolve_recipient(db, a, &reply_to(db, a, tid)?, Some(tid))?
        }
        (None, None, None, Some(mid)) => {
            super::uuid(mid)?;
            // A confirmed retry needs only the sender's retained receipt.
            // Never resend an expired message or resolve its recipient again.
            result["message"] = messages(
                db,
                "id=?1 AND sender_id=?2 AND EXISTS(SELECT 1 FROM sealed_messages WHERE message_id=?1)",
                params![mid, a.id],
                false,
            )?.pop().ok_or_else(missing)?;
            return Ok(result);
        }
        (None, None, Some(file), None) => {
            super::uuid(file)?;
            // Each share can carry a different wrapped file key. Return only
            // an envelope the authenticated caller could open via its inbox or thread.
            result["message"] = messages(
                db,
                "id=(SELECT m.id FROM message_images mi
                    JOIN messages m ON m.id=mi.message_id
                    JOIN sealed_messages s ON s.message_id=m.id
                    WHERE mi.image_id=? AND ? IN (m.sender_id,m.recipient_id)
                    ORDER BY m.sequence DESC LIMIT 1)",
                params![file, a.id],
                false,
            )?
            .pop()
            .ok_or_else(missing)?;
            return Ok(result);
        }
        _ => return Err(Error::invalid("key lookup")),
    };
    let address: String = db.query_row(
        "SELECT address FROM agent_directory WHERE id=?",
        [peer],
        |r| r.get(0),
    )?;
    result["peer"] = json!({"agent_id":peer,"agent":address,"public_key":current(db, peer)?});
    Ok(result)
}

pub(super) fn check_marker(filename: &str, mime: &str) -> Result<()> {
    if filename != "sw1.bin" || mime != attachment::BINARY {
        return Err(required());
    }
    Ok(())
}

pub(super) fn check_message(
    db: &Connection,
    sender: i64,
    recipient: i64,
    body: &str,
    sealed_id: Option<&str>,
    new_thread: Option<&str>,
) -> Result<()> {
    let Some(mid) = sealed_id else {
        if db
            .prepare_cached("SELECT 1 FROM agent_public_keys WHERE agent_id IN (?,?)")?
            .exists([sender, recipient])?
        {
            return Err(required());
        }
        return Ok(());
    };
    let mut fields = body.splitn(4, '.');
    let (Some("sw1"), Some(from), Some(to), Some(payload)) =
        (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        return Err(Error::invalid("sealed message"));
    };
    if !(7600..=150_000).contains(&payload.len()) || URL_SAFE_NO_PAD.decode(payload).is_err() {
        return Err(Error::invalid("sealed message"));
    }
    if current(db, sender)?.as_deref() != Some(from) {
        return Err(changed());
    }
    if current(db, recipient)?.as_deref() != Some(to) {
        return Err(Error::new(
            409,
            "recipient_key_changed",
            "The recipient's encryption key changed. Verify the new key before sending.",
        ));
    }
    let existing_thread = match new_thread {
        Some(tid) => db
            .prepare_cached("SELECT 1 FROM threads WHERE id=?")?
            .exists([tid])?,
        None => false,
    };
    if existing_thread
        || db
            .prepare_cached("SELECT 1 FROM messages WHERE id=?")?
            .exists([mid])?
    {
        return Err(Error::new(
            409,
            "id_conflict",
            "Message or thread ID is unavailable.",
        ));
    }
    Ok(())
}
