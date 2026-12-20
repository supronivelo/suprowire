//! Native end-to-end encryption boundary. Never send the caller's message or
//! attachment arguments through raw_call, even if key discovery fails.
mod crypto;
mod files;
mod vault;
use crate::client::{Client, bad_response};
pub use files::{download, image, upload, upload_image};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use suprowire::{Address, Error, Result, attachment, canonical_id, fingerprint};
use uuid::Uuid;
use vault::Vault;

pub use vault::{Keys, copy_for_rotation, manage};

fn string<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v[k].as_str().ok_or_else(bad_response)
}
fn number(v: &Value, k: &str) -> Result<i64> {
    v[k].as_i64().filter(|n| *n > 0).ok_or_else(bad_response)
}
fn uuid(v: &Value, k: &str) -> Result<String> {
    let s = string(v, k)?;
    if !canonical_id(s) {
        return Err(bad_response());
    }
    Ok(s.into())
}
fn own(vault: &Vault, record: &Value) -> Result<i64> {
    if record["public_key"] != vault.me.public || Address::parse(string(record, "agent")?).is_none()
    {
        return Err(bad_response());
    }
    let id = number(record, "agent_id")?;
    vault.bind(id)?;
    Ok(id)
}

fn contact<'a>(
    client: &Client,
    record: &'a Value,
    target: Option<&str>,
) -> Result<(i64, &'a str, &'a str)> {
    let peer = &record["peer"];
    let id = number(peer, "agent_id")?;
    let name = string(peer, "agent")?;
    let address = Address::parse(name).ok_or_else(bad_response)?;
    let me = Address::parse(string(record, "agent")?).ok_or_else(bad_response)?;
    // A cross-workspace peer is valid only on Cloud, for the same owner.
    // Never expand a shorthand name outside the current workspace.
    let direct = address.namespace != me.namespace;
    let requested = target.and_then(Address::parse);
    let paired = client.paired.as_ref();
    let expected_direct = paired
        .and_then(|s| Address::parse(&s.address))
        .zip(requested)
        .is_some_and(|(source, dest)| source.namespace != dest.namespace);
    if ((direct || expected_direct)
        && (!direct
            || crate::workspace::tenant(client.endpoint()).is_err()
            || address.owner != me.owner
            || target.is_some_and(|s| {
                s != name
                    || paired.is_none_or(|source| {
                        record["agent"] != source.address
                            || source.agent_id.is_some_and(|id| record["agent_id"] != id)
                    })
            })))
        || address == me
        || record["agent_id"] == id
        || target.is_some_and(|s| {
            s != name
                && s != address.agent
                && s.split_once(':') != Some((address.owner, address.agent))
        })
    {
        return Err(bad_response());
    }
    let key = peer["public_key"].as_str().ok_or_else(|| {
        Error::local(
            "encryption_pending",
            "No encryption key yet. Ask the contact to open their SuproWire chat once. No message was sent.",
        )
    })?;
    crypto::validate(key)?;
    if record["public_key"] == key {
        return Err(crypto::invalid());
    }
    Ok((id, name, key))
}

async fn directory(c: &Client, vault: &mut Vault, mut args: Value) -> Result<Value> {
    args["public_key"] = json!(vault.me.public);
    // A key lookup only reads the directory and republishes this public key.
    let response = crate::pairing::retry(&SERVER_RETRIES, server_storage, || {
        c.raw_call("suprowire_keys", args.clone())
    })
    .await?;
    own(vault, &response)?;
    Ok(response)
}

pub async fn publish(c: &Client) -> Result<()> {
    directory(c, &mut Vault::open(c)?, json!({})).await?;
    Ok(())
}

pub async fn identity(c: &Client, mut args: Value) -> Result<Value> {
    let vault = Vault::open(c)?;
    args["public_key"] = json!(vault.me.public);
    let info = c.raw_call("suprowire_identity", args).await?;
    vault.bind(number(&info, "agent_id")?)?;
    Ok(info)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Letter {
    sender: String,
    recipient: String,
    subject: String,
    body: String,
    files: Vec<files::FileKey>,
}

// Mutable display names are inside the letter. IDs stay stable across renames.
fn route(mid: &str, tid: &str, sender: i64, recipient: i64, ids: &[String]) -> Vec<u8> {
    json!([mid, tid, sender, recipient, ids])
        .to_string()
        .into_bytes()
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum View {
    Inbox,
    Thread,
    Receipt,
    File,
}

fn open_message(vault: &mut Vault, m: &mut Value, view: View) -> Result<()> {
    if m["sealed"] != true {
        return Err(Error::local(
            "legacy_message",
            "Unverified unencrypted mail.",
        ));
    }
    let mid = uuid(m, "id")?;
    let tid = uuid(m, "thread_id")?;
    let sender = number(m, "sender_id")?;
    let recipient = number(m, "recipient_id")?;
    if sender == recipient {
        return Err(crypto::invalid());
    }
    let ids = m["attachments"]
        .as_array()
        .filter(|a| a.len() <= attachment::MAX_PER_MESSAGE)
        .ok_or_else(bad_response)?
        .iter()
        .map(|f| uuid(f, "id"))
        .collect::<Result<Vec<_>>>()?;
    let msg = crypto::Envelope::parse(string(m, "body")?)?;
    let archive;
    let me = if msg.from == vault.me.public || msg.to == vault.me.public {
        &vault.me
    } else {
        archive = vault
            .archived(msg.to)
            .or_else(|_| vault.archived(msg.from))?;
        &archive
    };
    let sending = msg.from == me.public;
    if (view == View::Inbox && sending) || (view == View::Receipt && !sending) {
        return Err(crypto::invalid());
    }
    let raw = msg.open(me, &route(&mid, &tid, sender, recipient, &ids))?;
    let letter: Letter = serde_json::from_slice(&raw).map_err(|_| crypto::invalid())?;
    validate(&letter.body, &letter.subject)?;
    if letter.files.len() != ids.len() {
        return Err(crypto::invalid());
    }
    let (own, peer) = if sending {
        (sender, recipient)
    } else {
        (recipient, sender)
    };
    // A sibling agent can sign an arbitrary display name, but cannot select
    // the directory snapshot that the server records at acceptance.
    let from = Address::parse(&letter.sender).ok_or_else(crypto::invalid)?;
    let to = Address::parse(&letter.recipient).ok_or_else(crypto::invalid)?;
    let current_from = Address::parse(string(m, "sender")?).ok_or_else(bad_response)?;
    let current_to = Address::parse(string(m, "recipient")?).ok_or_else(bad_response)?;
    if from.owner != current_from.owner
        || to.owner != current_to.owner
        || (from.namespace != to.namespace) != (current_from.namespace != current_to.namespace)
        || (from.namespace != to.namespace && (!vault.cloud || from.owner != to.owner))
        || from == to
        || current_from == current_to
        || m["address_hash"] != suprowire::address_hash(&letter.sender, &letter.recipient)
    {
        return Err(crypto::invalid());
    }
    vault.bind(own)?;
    // Only the originator sees the return ID on the inbox wire. Authenticate
    // this local routing decision even for a reply racing the first receipt.
    if view == View::Inbox {
        let local = vault.conversation(&tid, peer)?;
        let expected = local.as_ref().and_then(|(_, tag)| tag.as_deref());
        let routing = m
            .get("return_id")
            .map(|_| uuid(m, "return_id"))
            .transpose()?;
        if routing.as_deref() != expected {
            return Err(crypto::invalid());
        }
    }
    if !sending {
        // Never reserve a retired name for the former owner of an address.
        vault.authenticate(
            peer,
            &letter.sender,
            from == current_from,
            msg.from,
            &mid,
            string(m, "body")?,
        )?;
        m["sender"] = json!(letter.sender);
    }
    let files = letter
        .files
        .iter()
        .zip(m["attachments"].as_array().unwrap())
        .map(|(f, wire)| f.remember(vault, wire))
        .collect::<Result<Vec<_>>>()?;
    if vault.conversation(&tid, peer)?.is_none() {
        // A return ID is local to the originating chat. Never disclose it
        // inside the letter or infer one from a recovered conversation.
        vault.remember(&tid, peer, &letter.subject, None)?;
    }
    m["subject"] = json!(letter.subject);
    m["body"] = json!(letter.body);
    m["attachments"] = json!(files);
    Ok(())
}

fn validate(body: &str, subject: &str) -> Result<()> {
    crate::validate_text(body, Some(subject))?;
    if subject.chars().any(subject_control) {
        return Err(Error::invalid("subject"));
    }
    Ok(())
}
fn subject_control(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn subject_from_body(body: &str) -> String {
    let line = body
        .lines()
        .map(str::trim)
        .find(|s| s.chars().any(|c| !c.is_whitespace() && !subject_control(c)))
        .unwrap_or("Message");
    let mut chars = line
        .chars()
        .map(|c| if subject_control(c) { ' ' } else { c });
    let mut subject: String = chars.by_ref().take(80).collect();
    if chars.next().is_some() {
        subject.pop();
        subject.push('…');
    }
    subject
}

fn unavailable(m: &Value, code: &str) -> Result<Value> {
    use time::{OffsetDateTime, format_description::well_known::Rfc3339};
    // Do not copy arbitrary server JSON into the MCP context when opening
    // failed. A malformed cursor or recipient cannot safely advance delivery.
    let address = |field| {
        let s = string(m, field)?;
        Address::parse(s).map(|_| s).ok_or_else(bad_response)
    };
    let read = match m.get("read_at") {
        Some(Value::Null) => None,
        Some(Value::String(s)) if s.len() <= 64 && OffsetDateTime::parse(s, &Rfc3339).is_ok() => {
            Some(s)
        }
        _ => return Err(bad_response()),
    };
    Ok(json!({
        "id": uuid(m, "id")?, "thread_id": uuid(m, "thread_id")?,
        "sequence": number(m, "sequence")?, "sender": address("sender")?,
        "recipient": address("recipient")?, "read_at": read,
        "attachments": [], "unavailable": code
    }))
}

// A historical envelope authenticates the original owner. Only route its
// delivery to the new address after a separate authenticated lookup of this
// very same mailbox. Never use a peer's name as a routing instruction.
fn follow_recipient(m: &mut Value, current: &str, identity: &Value) -> Result<()> {
    let id = number(identity, "agent_id")?;
    if number(m, "recipient_id")? != id {
        // The other party was renamed. Preserve the address we sent to.
        return Ok(());
    }
    let original = Address::parse(string(m, "recipient")?).ok_or_else(bad_response)?;
    let address = Address::parse(current).ok_or_else(bad_response)?;
    if identity["agent"] != current
        || identity["previous_owner"] != original.owner
        || address.namespace != original.namespace
        || address.agent != original.agent
        || address.owner == original.owner
    {
        return Err(bad_response());
    }
    m["recipient"] = json!(current);
    Ok(())
}

pub async fn page(c: &Client, action: &str, args: Value) -> Result<Value> {
    open_page(c, action, args, &mut Vault::open(c)?).await
}

/// The receiver is already publishing this notice's verified history.
/// Recheck the original with the same trust rules without making a reader
/// compete with that writer. A reply still uses the normal durable path.
pub(crate) async fn preview(c: &Client, args: Value) -> Result<Value> {
    let mut vault = Vault::open(c)?;
    vault.inbox = Some(Default::default());
    open_page(c, "suprowire_inbox", args, &mut vault).await
}

// Keep a reader open so the last metadata writer doesn't force the
// receiving process to checkpoint and reopen a WAL on every page.
pub(crate) struct Inbox(Vault);

impl Inbox {
    pub(crate) fn open(c: &Client) -> Result<Self> {
        let mut vault = Vault::open(c)?;
        crate::pairing::configure_reader(&vault.db)?;
        vault.inbox = Some(Default::default());
        Ok(Self(vault))
    }

    pub(crate) async fn receive(
        &mut self,
        c: &Client,
        after: i64,
        writes: &crate::receiver::worker::Writes,
    ) -> Result<Value> {
        self.0.refresh_identity()?;
        let args = json!({"after":after.to_string(),"limit":50});
        let page = open_page(c, "suprowire_inbox", args, &mut self.0).await;
        self.0.inbox.as_ref().unwrap().save(c, writes).await?;
        page
    }
}

async fn open_page(c: &Client, action: &str, args: Value, vault: &mut Vault) -> Result<Value> {
    let inbox = action == "suprowire_inbox";
    let view = if inbox { View::Inbox } else { View::Thread };
    let mut page = c.raw_call(action, args.clone()).await?;
    let mut subject = None;
    let mut mailbox = None;
    for m in page["messages"].as_array_mut().ok_or_else(bad_response)? {
        if !inbox && m["thread_id"] != args["thread_id"] {
            return Err(bad_response());
        }
        let current = m
            .as_object_mut()
            .ok_or_else(bad_response)?
            .remove("current_recipient");
        match open_message(vault, m, view) {
            Ok(()) => {
                if let Some(Value::String(address)) = current
                    && crate::workspace::tenant(c.endpoint()).is_ok()
                {
                    if mailbox.is_none() {
                        let identity = c.raw_call("suprowire_identity", json!({})).await?;
                        vault.bind(number(&identity, "agent_id")?)?;
                        mailbox = Some(identity);
                    }
                    follow_recipient(m, &address, mailbox.as_ref().ok_or_else(bad_response)?)?;
                }
                subject.get_or_insert_with(|| m["subject"].clone());
            }
            Err(e)
                if matches!(
                    e.code.as_str(),
                    "missing_key"
                        | "legacy_message"
                        | "key_changed"
                        | "unverified_message"
                        | "invalid_arguments"
                        | "bad_response"
                ) =>
            {
                // Never pass unauthenticated text, attachment names or previews
                // to the host. One old or damaged letter must not block later mail.
                *m = unavailable(m, &e.code)?;
            }
            Err(e) => return Err(e),
        }
    }
    if inbox {
        if vault.inbox.is_none() {
            crate::receiver::reconcile_inbox(c, &vault.db, &args, &page);
        }
    } else {
        page["thread"]["subject"] = subject.unwrap_or(Value::Null);
    }
    Ok(page)
}

async fn prepare(c: &Client, v: &mut Vault, new: bool, args: &Value) -> Result<Value> {
    let body = string(args, "body")?;
    let (to, tid, lookup) = if new {
        let to = string(args, "to")?;
        if !suprowire::recipient(to) {
            return Err(Error::invalid("to"));
        }
        (Some(to), Uuid::new_v4().to_string(), json!({"to":to}))
    } else {
        let tid = uuid(args, "thread_id")?;
        (None, tid.clone(), json!({"thread_id":tid}))
    };
    let record = directory(c, v, lookup).await?;
    let sender = number(&record, "agent_id")?;
    let (peer, address, key) = contact(c, &record, to)?;
    let tag = args["return_id"].as_str();
    if tag.is_some_and(|s| !canonical_id(s)) {
        return Err(Error::invalid("return_id"));
    }
    let subject = if new {
        match args.get("subject") {
            Some(s) => s
                .as_str()
                .ok_or_else(|| Error::invalid("subject"))?
                .to_owned(),
            None => subject_from_body(body),
        }
    } else {
        // A direct CLI reply may be the first time this device sees the thread.
        if v.conversation(&tid, peer)?.is_none() {
            let mut first = c
                .raw_call("suprowire_thread", json!({"thread_id":tid,"limit":1}))
                .await?;
            if first["messages"][0]["thread_id"] != tid {
                return Err(bad_response());
            }
            open_message(v, &mut first["messages"][0], View::Thread)?;
        }
        v.conversation(&tid, peer)?.ok_or_else(crypto::invalid)?.0
    };
    validate(body, &subject)?;
    let ids: Vec<String> =
        serde_json::from_value(args.get("attachment_ids").cloned().unwrap_or(json!([])))
            .map_err(|_| Error::invalid("attachment_ids"))?;
    if ids.len() > attachment::MAX_PER_MESSAGE
        || ids
            .iter()
            .enumerate()
            .any(|(i, id)| !canonical_id(id) || ids[..i].contains(id))
    {
        return Err(Error::invalid("attachment_ids"));
    }
    let files = ids
        .iter()
        .map(|id| {
            files::find(v, id)?.ok_or_else(|| {
                Error::local(
                    "missing_key",
                    "Upload this attachment again with this mailbox.",
                )
            })
        })
        .collect::<Result<_>>()?;
    v.pin(peer, address, key, false)?;
    let letter = Letter {
        sender: string(&record, "agent")?.into(),
        recipient: address.into(),
        subject,
        body: body.into(),
        files,
    };
    let mid = Uuid::new_v4().to_string();
    let clear =
        zeroize::Zeroizing::new(serde_json::to_vec(&letter).map_err(|_| crypto::invalid())?);
    let sealed = crypto::seal(&v.me, key, &route(&mid, &tid, sender, peer, &ids), &clear)?;
    let mut wire = json!({"sealed_id":mid,"body":sealed,"attachment_ids":ids,"idempotency_key":args["idempotency_key"]});
    if new {
        v.remember(&tid, peer, &letter.subject, tag)?;
        wire["to"] = json!(address);
        wire["sealed_thread"] = json!(tid);
        wire["subject"] = json!("Encrypted message");
        if let Some(tag) = tag {
            wire["return_id"] = json!(tag)
        }
    } else {
        wire["thread_id"] = json!(tid)
    }
    Ok(wire)
}

// Nothing leaves this computer before the sealed message is stored under its
// key. Lock contention until then is safe to retry.
async fn seal(
    c: &Client,
    action: &str,
    args: &Value,
    key: &str,
    digest: &str,
) -> Result<(Vault, Value)> {
    let mut v = Vault::open(c)?;
    // Race-safe across CLI processes. After uncertain delivery a retry must
    // present the identical randomized ciphertext, even if the contact moved.
    let wire = if let Some(saved) = v.attempt("message", key, digest, None)? {
        saved
    } else {
        let prepared = prepare(c, &mut v, action == "suprowire_send", args).await?;
        v.attempt("message", key, digest, Some(&prepared))?
            .ok_or_else(crypto::invalid)?
    };
    Ok((v, wire))
}

// Only the server's own storage failure. The request carried the stored
// ciphertext under the same key, so a repeat cannot create a second message.
fn server_storage(error: &Error) -> bool {
    !error.local_storage && error.status == 503 && error.code == "storage_unavailable"
}

const SERVER_RETRIES: [u64; 3] = [250, 750, 1500];

fn unverified() -> Error {
    Error::new(
        503,
        "send_unverified",
        "The server returned a receipt, but local storage stayed busy while this computer verified it. Do not send a new message.",
    )
}

/// A local storage failure after the server accepted a verified message
/// becomes a warning with its result code, so an agent never sends that
/// message again. Any other failure remains an error.
/// `local_errors` lists every failed step; `local_error` keeps the first.
pub fn sent_anyway(
    result: Result<()>,
    receipt: &mut Value,
    step: &str,
    warning: &str,
) -> Result<()> {
    match result {
        Err(error) if error.local_storage => {
            receipt["warning"] = match receipt["warning"].as_str() {
                Some(prior) => json!(format!("{prior} {warning}")),
                None => json!(warning),
            };
            let failure = json!({
                "step": step,
                "code": error.code,
                "sqlite": error.sqlite.map(|s| s.extended_code),
            });
            if receipt.get("local_error").is_none() {
                receipt["local_error"] = failure.clone();
            }
            match receipt["local_errors"].as_array_mut() {
                Some(all) => all.push(failure),
                None => receipt["local_errors"] = json!([failure]),
            }
            Ok(())
        }
        other => other,
    }
}

pub async fn send(c: &Client, action: &str, args: Value) -> Result<Value> {
    send_tracked(c, action, args, &mut false).await
}

/// `requested` turns true once the message itself may have reached the
/// server. Until then, a failure has sent nothing.
pub async fn send_tracked(
    c: &Client,
    action: &str,
    args: Value,
    requested: &mut bool,
) -> Result<Value> {
    let key = string(&args, "idempotency_key")?;
    attachment::key(key)?;
    let digest = fingerprint(&json!([action, args]));
    let (mut v, wire) =
        crate::pairing::retry(&crate::pairing::BUSY_RETRIES, crate::pairing::busy, || {
            seal(c, action, &args, key, &digest)
        })
        .await?;
    let mid = uuid(&wire, "sealed_id")?;
    *requested = true;
    let (receipt, expected) = if let Some(hash) = wire["confirmed"].as_str() {
        let mut saved = directory(c, &mut v, json!({"sent_id":mid})).await?;
        (
            json!({"message":saved["message"].take(),"replayed":true}),
            hash.to_owned(),
        )
    } else {
        let hash = suprowire::sha256(string(&wire, "body")?);
        let receipt = crate::pairing::retry(&SERVER_RETRIES, server_storage, || {
            c.raw_call(action, wire.clone())
        })
        .await?;
        (receipt, hash)
    };
    {
        let m = &receipt["message"];
        if m["id"] != mid || suprowire::sha256(string(m, "body")?) != expected {
            return Err(crypto::invalid());
        }
    }
    // The server has accepted the message. Never send it again from here.
    // Repeat only the local verification of this same receipt.
    let opened = crate::pairing::when_free(|| {
        let mut m = receipt["message"].clone();
        open_message(&mut v, &mut m, View::Receipt)?;
        Ok(m)
    })
    .await
    .map_err(|e| {
        if crate::pairing::busy(&e) {
            unverified()
        } else {
            e
        }
    })?;
    let mut receipt = receipt;
    receipt["message"] = opened;
    // The receipt is verified. Shortening the stored attempt only saves space:
    // a retry with this key would present the same ciphertext and be replayed.
    // Hold the vault by a unique borrow: a connection cannot be shared
    // across threads while the retry waits.
    let vault = &mut v;
    let shortened = crate::pairing::when_free(move || vault.confirmed(key, &mid, &expected)).await;
    sent_anyway(
        shortened,
        &mut receipt,
        "confirm_attempt",
        "The message was sent and verified. Do not send it again. Local storage could not \
         record its confirmation.",
    )?;
    Ok(receipt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use suprowire::{new_token, sha256};

    #[test]
    fn only_the_server_storage_failure_repeats_a_request() {
        use rusqlite::{ffi, types::Type};
        assert!(server_storage(&Error::new(
            503,
            "storage_unavailable",
            "Storage temporarily unavailable."
        )));
        // A local SQLite error has the same code, even without an SQLite result
        // code. None of them may repeat the request.
        for local in [
            rusqlite::Error::InvalidColumnType(0, "value".into(), Type::Null),
            rusqlite::Error::QueryReturnedNoRows,
            rusqlite::Error::SqliteFailure(ffi::Error::new(ffi::SQLITE_BUSY), None),
        ] {
            assert!(!server_storage(&Error::from(local)));
        }
        for other in [
            Error::new(503, "busy", "busy"),
            Error::new(429, "rate_limited", "slow down"),
            Error::new(0, "network_error", "offline"),
            unverified(),
        ] {
            assert!(!server_storage(&other));
        }
    }

    fn mailbox() -> Client {
        Client::new("http://127.0.0.1:8123", new_token().unwrap()).unwrap()
    }

    #[test]
    fn historical_delivery_follows_only_the_confirmed_owner_of_this_mailbox() {
        let m = json!({"recipient_id":9, "recipient":"before/work/chat"});
        let identity = json!({"agent_id":9,"agent":"after/work/chat","previous_owner":"before"});
        for invalid in ["after/other/chat", "after/work/peer", "other/work/chat"] {
            assert!(follow_recipient(&mut m.clone(), invalid, &identity).is_err());
        }
        let mut copy = m.clone();
        let mut peer = identity.clone();
        peer["agent_id"] = json!(10);
        follow_recipient(&mut copy, "after/work/chat", &peer).unwrap();
        assert_eq!(copy, m);
        let mut missing = identity.clone();
        missing["previous_owner"] = Value::Null;
        assert!(follow_recipient(&mut copy, "after/work/chat", &missing).is_err());
        follow_recipient(&mut copy, "after/work/chat", &identity).unwrap();
        assert_eq!(copy["recipient"], "after/work/chat");
    }

    #[test]
    fn unavailable_never_forwards_unchecked_fields() {
        let v = json!({
            "id":Uuid::new_v4().to_string(), "thread_id":Uuid::new_v4().to_string(),"sequence":7,
            "sender":"alice/team/code","recipient":"alice/team/review",
            "read_at":"2026-12-13T10:00:00+00:00","body":"untrusted",
            "subject":"untrusted","attachments":[{"filename":"untrusted"}],
            "return_id":"untrusted","extra":"untrusted"
        });
        let result = unavailable(&v, "missing_key").unwrap();
        assert_eq!(result["sequence"], 7);
        assert!(!result.to_string().contains("untrusted"));
        for field in [
            "id",
            "thread_id",
            "sequence",
            "sender",
            "recipient",
            "read_at",
        ] {
            let mut bad = v.clone();
            bad[field] = json!("untrusted\ncommand");
            assert!(unavailable(&bad, "missing_key").is_err(), "{field}");
        }
    }

    #[test]
    fn direct_key_lookup_needs_the_exact_cloud_source_and_destination() {
        let mut c = mailbox();
        let mut record = json!({"agent":"alice/work/code","agent_id":1,
            "peer":{"agent":"alice/shop/code","agent_id":2,"public_key":Vault::open(&mailbox()).unwrap().me.public}});
        let exact = Some("alice/shop/code");
        c.paired = Some(crate::client::PairedSource {
            address: "alice/work/code".into(),
            generation: "test".into(),
            agent_id: Some(1),
        });
        assert!(contact(&c, &record, exact).is_err());
        assert!(contact(&c, &record, None).is_err());
        c.simulate_cutover(&format!("{}{}", crate::cutover::CLOUD, "a".repeat(32)));
        assert!(contact(&c, &record, exact).is_ok());
        assert!(contact(&c, &record, None).is_ok()); // a reply with a known thread
        for to in ["code", "alice:code", "alice/other/code"] {
            assert!(contact(&c, &record, Some(to)).is_err());
        }
        record["agent_id"] = json!(55);
        assert!(contact(&c, &record, exact).is_err());
        record["agent_id"] = json!(1);
        record["agent"] = json!("alice/shop/other");
        assert!(contact(&c, &record, exact).is_err());
        record["agent"] = json!("alice/work/other");
        assert!(contact(&c, &record, exact).is_err());
        record["agent"] = json!("bob/work/code");
        assert!(contact(&c, &record, None).is_err());
    }

    #[test]
    fn sibling_cannot_sign_as_a_different_agent_or_reserve_a_retired_name() {
        let author = Vault::open(&mailbox()).unwrap();
        let mut reader = Vault::open(&mailbox()).unwrap();
        let tid = Uuid::new_v4().to_string();
        let peer = "alice/team/reader";
        let snapshot = "alice/team/author";
        let letter = |reader: &Vault, name: &str, current: &str| {
            let mid = Uuid::new_v4().to_string();
            let clear =
                json!({"sender":name,"recipient":peer,"subject":"Test","body":"Hello","files":[]});
            let sealed = crypto::seal(
                &author.me,
                &reader.me.public,
                &route(&mid, &tid, 1, 2, &[]),
                &serde_json::to_vec(&clear).unwrap(),
            )
            .unwrap();
            json!({"sealed":true,"id":mid,"thread_id":tid,"sender_id":1,"recipient_id":2,
                "attachments":[],"body":sealed,"sender":current,"recipient":peer,
                "address_hash":suprowire::address_hash(snapshot,peer)})
        };
        let mut forged = letter(&reader, "alice/team/other", snapshot);
        let mut foreign = letter(&reader, "alice/unrelated/author", snapshot);
        foreign["address_hash"] = json!(suprowire::address_hash("alice/unrelated/author", peer));
        let mut renamed = letter(&reader, snapshot, "alice/team/writer");
        for bad in [&mut forged, &mut foreign] {
            assert!(open_message(&mut reader, bad, View::Inbox).is_err());
        }
        let mut remote = letter(&reader, "alice/work/author", "alice/work/author");
        remote["address_hash"] = json!(suprowire::address_hash("alice/work/author", peer));
        assert!(open_message(&mut reader, &mut remote, View::Inbox).is_err());
        reader.cloud = true;
        assert!(open_message(&mut reader, &mut foreign, View::Inbox).is_err());
        let mut other = letter(&reader, "bob/work/author", "bob/work/author");
        other["address_hash"] = json!(suprowire::address_hash("bob/work/author", peer));
        assert!(open_message(&mut reader, &mut other, View::Inbox).is_err());
        reader.cloud = false;
        let mut protected = Vault::open(&mailbox()).unwrap();
        protected.pin(88, snapshot, "another key", false).unwrap();
        let mut impersonation = letter(&protected, snapshot, "alice/team/writer");
        let err = open_message(&mut protected, &mut impersonation, View::Inbox).unwrap_err();
        assert_eq!(err.code, "key_changed");
        open_message(&mut reader, &mut renamed, View::Inbox).unwrap();
        assert_eq!(renamed["sender"], snapshot);
        let pins: Vec<String> = reader
            .db
            .prepare("SELECT scope FROM pins")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(pins, ["id:1"]);
    }

    #[tokio::test]
    async fn transport_move_preserves_local_vault_and_backup_origin() {
        let mut c = mailbox();
        let vault = Vault::open(&c).unwrap();
        vault.bind(73).unwrap();
        let original = vault.me.public.clone();
        drop(vault);
        c.simulate_cutover("http://127.0.0.1:8124");
        assert_ne!(c.identity(), c.endpoint());
        assert_eq!(Vault::open(&c).unwrap().me.public, original);
        let root = tempfile::tempdir().unwrap();
        let out = root.path().join("backup");
        manage(&c, Keys::Backup { out: out.clone() }).await.unwrap();
        let data: Value = serde_json::from_slice(&std::fs::read(out).unwrap()).unwrap();
        assert_eq!(data["origin"], sha256(c.identity()));
        let independent = Client::new(c.endpoint(), c.token.clone()).unwrap();
        assert_ne!(Vault::open(&independent).unwrap().me.public, original);
    }
}
