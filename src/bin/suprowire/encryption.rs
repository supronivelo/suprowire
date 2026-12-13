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
pub use vault::{Keys, manage};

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

fn contact<'a>(record: &'a Value, target: Option<&str>) -> Result<(i64, &'a str, &'a str)> {
    let peer = &record["peer"];
    let id = number(peer, "agent_id")?;
    let name = string(peer, "agent")?;
    let address = Address::parse(name).ok_or_else(bad_response)?;
    let me = Address::parse(string(record, "agent")?).ok_or_else(bad_response)?;
    if address.namespace != me.namespace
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
            "No encryption key yet. Ask the contact to start SuproWire 1.0 or later. No message was sent.",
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
    let response = c.raw_call("suprowire_keys", args).await?;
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
        return Err(Error::local("legacy_message", "Unverified pre-1.0 mail."));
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
    let (own, peer, name, key) = if sending {
        (sender, recipient, &letter.recipient, msg.to)
    } else {
        (recipient, sender, &letter.sender, msg.from)
    };
    let key = key.to_owned();
    for (field, original) in [("sender", &letter.sender), ("recipient", &letter.recipient)] {
        let current = Address::parse(string(m, field)?).ok_or_else(bad_response)?;
        let signed = Address::parse(original).ok_or_else(crypto::invalid)?;
        if signed.owner != current.owner {
            return Err(crypto::invalid());
        }
    }
    vault.bind(own)?;
    // Only the originator sees the return ID on the inbox wire. Authenticate
    // this local routing decision even for a reply racing the first receipt.
    if view == View::Inbox {
        let local = vault.conversation(&tid, peer)?;
        let expected = local.as_ref().and_then(|(_, tag)| tag.as_deref());
        if m["return_id"].as_str() != expected {
            return Err(crypto::invalid());
        }
    }
    if !sending {
        vault.authenticate(peer, name, &key, &mid, string(m, "body")?)?;
        if m["sender"] != *name {
            // Display the authenticated address on an incoming message. An
            // untrusted directory cannot rename the sender in a chat preview.
            m["sender"] = json!(name);
        }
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

pub async fn page(c: &Client, action: &str, args: Value) -> Result<Value> {
    let mut vault = Vault::open(c)?;
    let inbox = action == "suprowire_inbox";
    let view = if inbox { View::Inbox } else { View::Thread };
    let mut page = c.raw_call(action, args.clone()).await?;
    let mut subject = None;
    for m in page["messages"].as_array_mut().ok_or_else(bad_response)? {
        if !inbox && m["thread_id"] != args["thread_id"] {
            return Err(bad_response());
        }
        match open_message(&mut vault, m, view) {
            Ok(()) => {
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
                *m = json!({"id":m["id"],"thread_id":m["thread_id"],"sequence":m["sequence"],
                    "sender":m["sender"],"recipient":m["recipient"],"read_at":m["read_at"],
                    "attachments":[],"unavailable":e.code});
            }
            Err(e) => return Err(e),
        }
    }
    if !inbox {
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
    let (peer, address, key) = contact(&record, to)?;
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

pub async fn send(c: &Client, action: &str, args: Value) -> Result<Value> {
    let key = string(&args, "idempotency_key")?;
    attachment::key(key)?;
    let mut v = Vault::open(c)?;
    let digest = fingerprint(&json!([action, args]));
    // Race-safe across CLI processes. After uncertain delivery a retry must
    // present the identical randomized ciphertext, even if the contact moved.
    let wire = if let Some(saved) = v.attempt("message", key, &digest, None)? {
        saved
    } else {
        let prepared = prepare(c, &mut v, action == "suprowire_send", &args).await?;
        v.attempt("message", key, &digest, Some(&prepared))?
            .ok_or_else(crypto::invalid)?
    };
    let mid = uuid(&wire, "sealed_id")?;
    let (mut receipt, expected) = if let Some(hash) = wire["confirmed"].as_str() {
        let mut saved = directory(c, &mut v, json!({"sent_id":mid})).await?;
        (
            json!({"message":saved["message"].take(),"replayed":true}),
            hash.to_owned(),
        )
    } else {
        let hash = suprowire::sha256(string(&wire, "body")?);
        (c.raw_call(action, wire).await?, hash)
    };
    let m = &mut receipt["message"];
    if m["id"] != mid || suprowire::sha256(string(m, "body")?) != expected {
        return Err(crypto::invalid());
    }
    open_message(&mut v, m, View::Receipt)?;
    v.confirmed(key, &mid, &expected)?;
    Ok(receipt)
}
