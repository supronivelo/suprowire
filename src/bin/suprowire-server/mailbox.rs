//! Two-party mailboxes. The caller supplies an authenticated agent and transaction.
use crate::accounts::{Agent, timestamp};
use crate::db::{self, Connection, OptionalExtension, Params, Row, params};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};
use suprowire::{Address, Error, Result, attachment, canonical_id, fingerprint, images, sha256};
use uuid::Uuid;

#[path = "encryption.rs"]
mod encryption;

const CONTACTS: &str = "SELECT id,address FROM agent_directory
    WHERE namespace=?1 AND deleted=0 AND active=1 AND id<>?2
      AND (owner=?3 OR (visibility='namespace' AND ?4='namespace'))
      AND NOT EXISTS(SELECT 1 FROM project_returns r WHERE r.agent_id=?2 AND r.parent_id<>agent_directory.id)";
// Schema 1 already stores opaque BLOBs. Keep the table names for existing databases.
const ATTACHMENT_FIELDS: &str = "i.id,i.filename,i.mime_type,i.size_bytes,i.sha256,i.created_at";
const MAX_STORAGE: i64 = 100 * 1024 * 1024;
const MAX_ATTACHMENTS: i64 = 512;
const MAX_UNSHARED: i64 = 32;

fn missing() -> Error {
    Error::new(404, "not_found", "This resource is unavailable.")
}
fn conflict() -> Error {
    Error::new(
        409,
        "idempotency_conflict",
        "This key already has a different payload.",
    )
}
fn now() -> String {
    timestamp(crate::accounts::now_utc())
}
fn id() -> String {
    Uuid::new_v4().to_string()
}

fn text(s: &str, field: &str, limit: usize) -> Result<()> {
    if s.trim().is_empty() || s.contains('\0') || s.chars().count() > limit {
        return Err(Error::invalid(field));
    }
    Ok(())
}

fn uuid(s: &str) -> Result<()> {
    if canonical_id(s) {
        Ok(())
    } else {
        Err(Error::invalid("id"))
    }
}

fn identity(db: &Connection, a: &Agent) -> Result<Value> {
    let mut stmt = db.prepare_cached(&format!("{CONTACTS}
        AND NOT EXISTS(SELECT 1 FROM project_returns WHERE agent_id=agent_directory.id) ORDER BY address"))?;
    let contacts = stmt
        .query_map(params![a.namespace, a.id, a.owner, a.visibility], |r| {
            Ok(json!({"agent":r.get::<_,String>(1)?}))
        })?
        .collect::<db::Result<Vec<_>>>()?;
    Ok(json!({
        "agent_id": a.id, "namespace": a.namespace,
        "namespace_id": crate::administration::namespace_id(db, &a.namespace)?,
        "agent": a.address, "visibility": a.visibility, "creation_type": a.creation_type,
        "contacts": contacts,
    }))
}

fn thread(db: &Connection, a: &Agent, tid: &str) -> Result<Value> {
    uuid(tid)?;
    db.query_row(
        "SELECT t.subject, x.address, y.address
        FROM threads t JOIN agent_directory x ON t.first_id=x.id JOIN agent_directory y ON t.second_id=y.id
        WHERE t.id=? AND ? IN (t.first_id,t.second_id)",
        params![tid, a.id],
        |r| {
            Ok(json!({"id":tid, "subject":r.get::<_,String>(0)?,
            "participants":[r.get::<_,String>(1)?,r.get::<_,String>(2)?]}))
        },
    )
    .optional()?
    .ok_or_else(missing)
}

fn reply_to(db: &Connection, a: &Agent, tid: &str) -> Result<String> {
    uuid(tid)?;
    db.query_row(
        "SELECT peer.address FROM threads t JOIN agent_directory peer
         ON peer.id=CASE WHEN t.first_id=?1 THEN t.second_id ELSE t.first_id END
         WHERE t.id=?2 AND ?1 IN (t.first_id,t.second_id)",
        params![a.id, tid],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(missing)
}

fn metadata(row: &Row<'_>, i: usize) -> db::Result<Value> {
    Ok(json!({
        "id": row.get::<_, String>(i)?,
        "filename": row.get::<_, String>(i+1)?,
        "mime_type": row.get::<_, String>(i+2)?,
        "size_bytes": row.get::<_, i64>(i+3)?,
        "sha256": row.get::<_, String>(i+4)?,
        "created_at": row.get::<_, String>(i+5)?,
    }))
}

// Apply the page limit before joining attachments. Never read attachment blobs on a page.
fn messages(db: &Connection, filter: &str, values: impl Params, inbox: bool) -> Result<Vec<Value>> {
    let sql = format!(
        "SELECT m.id,m.sequence,m.thread_id,t.subject,m.body,m.created_at,m.read_at,
        a.address,b.address,d.delivered_at,
        (SELECT prev.id FROM messages prev WHERE prev.thread_id=m.thread_id
         AND prev.sequence<m.sequence ORDER BY prev.sequence DESC LIMIT 1),{ATTACHMENT_FIELDS},r.return_id,
         m.sender_id,m.recipient_id,s.address_hash
        FROM (SELECT * FROM messages WHERE {filter}) m
        JOIN threads t ON t.id=m.thread_id JOIN agent_directory a ON a.id=m.sender_id
        JOIN agent_directory b ON b.id=m.recipient_id
        LEFT JOIN thread_returns r ON r.thread_id=t.id AND m.recipient_id=t.first_id
        LEFT JOIN delivery_receipts d ON d.message_id=m.id
        LEFT JOIN sealed_messages s ON s.message_id=m.id
        LEFT JOIN message_images mi ON mi.message_id=m.id
        LEFT JOIN images i ON i.id=mi.image_id ORDER BY m.sequence,mi.position"
    );
    let mut stmt = db.prepare_cached(&sql)?;
    let mut rows = stmt.query(values)?;
    let mut result: Vec<Value> = Vec::new();
    while let Some(r) = rows.next()? {
        #[cfg(target_arch = "wasm32")]
        let r = &r;
        let mid: String = r.get(0)?;
        if result.last().is_none_or(|m| m["id"] != mid) {
            result.push(json!({
                "id": mid,
                "sequence": r.get::<_, i64>(1)?,
                "thread_id": r.get::<_, String>(2)?,
                "subject": r.get::<_, String>(3)?,
                "body": r.get::<_, String>(4)?,
                "created_at": r.get::<_, String>(5)?,
                "read_at": r.get::<_, Option<String>>(6)?,
                "sender": r.get::<_, String>(7)?,
                "recipient": r.get::<_, String>(8)?,
                "sender_id": r.get::<_, i64>(18)?,
                "recipient_id": r.get::<_, i64>(19)?,
                "delivered_at": r.get::<_,Option<String>>(9)?,
                "previous_message_id": r.get::<_, Option<String>>(10)?,
                "attachments": [],
            }));
            if let Some(hash) = r.get::<_, Option<String>>(20)? {
                let item = result.last_mut().unwrap();
                item["sealed"] = json!(true);
                item["address_hash"] = json!(hash);
            }
            if inbox && let Some(tag) = r.get::<_, Option<String>>(17)? {
                result.last_mut().unwrap()["return_id"] = json!(tag);
            }
        }
        if r.get::<_, Option<String>>(11)?.is_some() {
            result.last_mut().unwrap()["attachments"]
                .as_array_mut()
                .unwrap()
                .push(metadata(r, 11)?);
        }
    }
    Ok(result)
}

fn page(
    db: &Connection,
    a: &Agent,
    tid: Option<String>,
    after: String,
    limit: usize,
    sw1: bool,
) -> Result<Value> {
    if after.len() > 19 || !after.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Error::invalid("after"));
    }
    let cursor = after.parse::<i64>().map_err(|_| Error::invalid("after"))?;
    if !(1..=50).contains(&limit) {
        return Err(Error::invalid("limit"));
    }
    let mut result = json!({});
    let mut items = if let Some(tid) = tid {
        result["thread"] = thread(db, a, &tid)?;
        messages(
            db,
            "thread_id=? AND sequence>? ORDER BY sequence LIMIT ?",
            params![tid, cursor, limit as i64 + 1],
            false,
        )?
    } else {
        messages(
            db,
            "recipient_id=? AND sequence>? ORDER BY sequence LIMIT ?",
            params![a.id, cursor, limit as i64 + 1],
            true,
        )?
    };
    let more = items.len() > limit;
    items.truncate(limit);
    // Older MCP processes can outlive a client update. They would display
    // ciphertext as ordinary mail and offer the encrypted files for download.
    if !sw1 {
        for item in &mut items {
            if item["sealed"] == true {
                item["subject"] = json!("SuproWire update required");
                item["body"] = json!(
                    "To read this encrypted message, update SuproWire and its plugin to version 1.0 or later. Then restart your AI app."
                );
                item["attachments"] = json!([]);
            }
        }
    }
    let last = items
        .last()
        .map(|m| m["sequence"].to_string())
        .unwrap_or(after);
    result["next_cursor"] = json!(more.then_some(&last));
    result["last_cursor"] = Value::String(last);
    result["messages"] = Value::Array(items);
    Ok(result)
}

struct Letter {
    return_id: Option<String>,
    sealed_id: Option<String>,
    to: String,
    subject: Option<String>,
    thread_id: String,
    body: String,
    ids: Vec<String>,
    key: String,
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

fn resolve_recipient(db: &Connection, a: &Agent, to: &str, thread_id: Option<&str>) -> Result<i64> {
    let unavailable = || Error::new(404, "invalid_recipient", "Select an available contact.");
    // A qualified name or a short name never leaves the caller's directory.
    // Only the hosted adapter can authorize a different namespace. Check the
    // returned ID against the exact live address and the original thread IDs
    // here too, so re-registering a retired name cannot redirect replies.
    #[cfg(target_arch = "wasm32")]
    if let Some(target) = Address::parse(to)
        && target.namespace != a.namespace
    {
        if target.owner != a.owner || crate::chat_access::is_return(db, a.id)? {
            return Err(unavailable());
        }
        let id = db
            .direct_recipient(a.id, to, thread_id)?
            .ok_or_else(unavailable)?;
        if id > 0
            && db
                .prepare_cached(
                    "SELECT 1 FROM agent_directory WHERE id=?1 AND address=?2 AND active=1
                     AND deleted=0 AND token_hash IS NOT NULL
                     AND (?3<>'' OR creation_type<>'automatic')
                     AND (?3='' OR EXISTS(SELECT 1 FROM threads WHERE id=?3 AND
                          ((first_id=?4 AND second_id=?1) OR (first_id=?1 AND second_id=?4))))",
                )?
                .exists(params![id, to, thread_id.unwrap_or_default(), a.id])?
        {
            return Ok(id);
        }
        return Err(unavailable());
    }
    let short = suprowire::name(to);
    let exact = match to.split_once(':') {
        Some((owner, agent)) => Address {
            owner,
            namespace: &a.namespace,
            agent,
        }
        .to_string(),
        None => to.to_owned(),
    };
    let mut query = db.prepare_cached(&format!(
        "{CONTACTS} AND (address=?5 OR (?6 AND name=?5))
              AND NOT EXISTS(SELECT 1 FROM project_returns r WHERE r.agent_id=agent_directory.id
                   AND (?7 OR r.parent_id<>?2)) AND
              (?7 OR EXISTS (SELECT 1 FROM threads WHERE id=?8
                AND agent_directory.id IN (first_id,second_id))) LIMIT 2"
    ))?;
    let matches = query
        .query_map(
            params![
                a.namespace,
                a.id,
                a.owner,
                a.visibility,
                exact,
                short,
                thread_id.is_none(),
                thread_id.unwrap_or_default()
            ],
            |r| r.get::<_, i64>(0),
        )?
        .collect::<db::Result<Vec<_>>>()?;
    match matches.as_slice() {
        [id] => Ok(*id),
        [] => Err(unavailable()),
        _ => Err(Error::new(
            409,
            "ambiguous_recipient",
            "Choose one of the matching contacts.",
        )),
    }
}

fn latest_sent(db: &Connection, a: &Agent, to: &str) -> Result<String> {
    // A reply is authorized by the original thread, not by permission to
    // start a conversation in the other direction. Only inspect the caller's
    // own sent mail. A reused address must never select a retired mailbox.
    #[cfg(target_arch = "wasm32")]
    if let Some(target) = Address::parse(to)
        && target.namespace != a.namespace
    {
        let (mid, thread, peer): (String, String, i64) = db
            .query_row(
                "SELECT id,thread_id,recipient_id FROM messages WHERE sender_id=? AND recipient_id=(
                    SELECT id FROM agents WHERE namespace=? AND owner=? AND name=? AND deleted=0
                ) ORDER BY sequence DESC LIMIT 1",
                params![a.id, target.namespace, target.owner, target.agent],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?
            .ok_or_else(missing)?;
        if resolve_recipient(db, a, to, Some(&thread))? != peer {
            return Err(missing());
        }
        return Ok(mid);
    }
    let contact = resolve_recipient(db, a, to, None)?;
    db.query_row(
        "SELECT id FROM messages WHERE sender_id=? AND recipient_id=?
         ORDER BY sequence DESC LIMIT 1",
        params![a.id, contact],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(missing)
}

// The first later message from the other participant is a conversation event.
// It does not assert that they answered any particular question.
fn delivery(
    db: &Connection,
    a: &Agent,
    message_id: Option<String>,
    to: Option<String>,
) -> Result<Value> {
    let mid = match (message_id, to) {
        (Some(id), None) => {
            uuid(&id)?;
            id
        }
        (None, Some(to)) if suprowire::recipient(&to) => latest_sent(db, a, &to)?,
        _ => return Err(Error::invalid("message_id or to")),
    };
    db.query_row("SELECT m.thread_id,b.address,m.created_at,d.delivered_at,m.read_at,
        (SELECT r.created_at FROM messages r WHERE r.thread_id=m.thread_id
          AND r.sender_id=m.recipient_id AND r.sequence>m.sequence ORDER BY r.sequence LIMIT 1)
        FROM messages m JOIN agent_directory b ON b.id=m.recipient_id
        LEFT JOIN delivery_receipts d ON d.message_id=m.id WHERE m.id=? AND m.sender_id=?",
        params![mid,a.id], |r| Ok(json!({
            "message_id":mid,"thread_id":r.get::<_,String>(0)?,"recipient":r.get::<_,String>(1)?,
            "created_at":r.get::<_,String>(2)?,"delivered_at":r.get::<_,Option<String>>(3)?,
            "read_at":r.get::<_,Option<String>>(4)?,"reply_in_thread_at":r.get::<_,Option<String>>(5)?
        }))).optional()?.ok_or_else(missing)
}

// An inbox and a thread both page by sequence. When two namespaces meet,
// advance both cursors past their previous high-water marks in this transaction.
fn next_sequence(db: &Connection, source: &str, target: &str) -> Result<i64> {
    if source == target {
        return Ok(db.query_row(
            "INSERT INTO namespace_sequences VALUES (?, 1)
             ON CONFLICT(namespace) DO UPDATE SET last_sequence=last_sequence+1
             RETURNING last_sequence",
            [source],
            |r| r.get(0),
        )?);
    }
    let next: i64 = db.query_row(
        "SELECT coalesce(max(last_sequence),0)+1 FROM namespace_sequences WHERE namespace IN (?,?)",
        [source, target],
        |r| r.get(0),
    )?;
    db.execute(
        "INSERT INTO namespace_sequences VALUES (?1,?3),(?2,?3)
         ON CONFLICT(namespace) DO UPDATE SET last_sequence=excluded.last_sequence",
        params![source, target, next],
    )?;
    Ok(next)
}

fn send(db: &Connection, a: &Agent, letter: Letter) -> Result<Value> {
    let Letter {
        to,
        subject,
        thread_id,
        body,
        ids,
        key: request_key,
        return_id,
        sealed_id,
    } = letter;
    attachment::key(&request_key)?;
    if let Some(mid) = &sealed_id {
        uuid(mid)?;
        uuid(&thread_id)?;
    } else {
        text(&body, "body", 16_000)?;
    }
    if ids.len() > attachment::MAX_PER_MESSAGE
        || ids
            .iter()
            .enumerate()
            .any(|(i, s)| !canonical_id(s) || ids[..i].contains(s))
    {
        return Err(Error::invalid("attachment_ids"));
    }
    let mut normalized = json!({"body":body,"idempotency_key":request_key,"attachment_ids":ids});
    if let Some(mid) = &sealed_id {
        normalized["sealed_id"] = json!(mid);
        if subject.is_some() {
            normalized["sealed_thread"] = json!(thread_id);
        }
    }
    let action = if let Some(s) = &subject {
        text(s, "subject", 160)?;
        if s.chars().any(subject_control) {
            return Err(Error::invalid("subject"));
        }
        if !suprowire::recipient(&to) {
            return Err(Error::invalid("to"));
        }
        if let Some(tag) = &return_id {
            uuid(tag)?;
            normalized["return_id"] = json!(tag);
        }
        normalized["to"] = json!(to);
        normalized["subject"] = json!(s);
        "relay_send"
    } else {
        normalized["thread_id"] = json!(thread_id);
        "relay_reply"
    };
    // Receipts predate the rename. A retry works even after a contact goes private.
    let digest = fingerprint(&Value::Array(vec![action.into(), normalized]));
    let prior = db
        .prepare_cached(
            "SELECT id,request_hash FROM messages WHERE sender_id=? AND idempotency_key=?",
        )?
        .query_row(params![a.id, request_key], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .optional()?;
    let replayed = prior.is_some();
    let mid = if let Some((mid, hash)) = prior {
        if hash != digest {
            return Err(conflict());
        }
        mid
    } else {
        // Resolve inside the same transaction as the send, after checking the
        // original receipt. A retry never changes recipient as contacts change.
        let recipient =
            resolve_recipient(db, a, &to, subject.is_none().then_some(thread_id.as_str()))?;
        let target = Address::parse(&to).map_or(a.namespace.as_str(), |addr| addr.namespace);
        if target != a.namespace && sealed_id.is_none() {
            return Err(encryption::required());
        }
        encryption::check_message(
            db,
            a.id,
            recipient,
            &body,
            sealed_id.as_deref(),
            subject.as_ref().map(|_| thread_id.as_str()),
        )?;
        for file_id in &ids {
            let (filename, mime) = db
                .query_row(
                    "SELECT filename,mime_type FROM images WHERE id=? AND agent_id=?",
                    params![file_id, a.id],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                )
                .optional()?
                .ok_or_else(missing)?;
            if sealed_id.is_some() {
                encryption::check_marker(&filename, &mime)?;
            }
        }
        if let Some(subject) = subject {
            db.execute(
                "INSERT INTO threads(id,first_id,second_id,subject) VALUES(?,?,?,?)",
                params![thread_id, a.id, recipient, subject],
            )?;
            if let Some(tag) = return_id {
                db.execute(
                    "INSERT INTO thread_returns(thread_id,return_id) VALUES(?,?)",
                    [&thread_id, &tag],
                )?;
            }
        }
        let sealed = sealed_id.is_some();
        let mid = sealed_id.unwrap_or_else(id);
        let sequence = next_sequence(db, &a.namespace, target)?;
        db.execute(
            "INSERT INTO messages(id,thread_id,sender_id,recipient_id,body,created_at,
            idempotency_key,request_hash,sequence) VALUES(?,?,?,?,?,?,?,?,?)",
            params![
                mid,
                thread_id,
                a.id,
                recipient,
                body,
                now(),
                request_key,
                digest,
                sequence
            ],
        )?;
        if sealed {
            // Compute this independently of what the sender claims inside
            // the letter. Keep history verifiable across directory renames.
            let address: String = db.query_row(
                "SELECT address FROM agent_directory WHERE id=?",
                [recipient],
                |r| r.get(0),
            )?;
            db.execute(
                "INSERT INTO sealed_messages(message_id,address_hash) VALUES(?,?)",
                params![mid, suprowire::address_hash(&a.address, &address)],
            )?;
        }
        for (i, file_id) in ids.iter().enumerate() {
            db.execute(
                "INSERT INTO message_images(message_id,image_id,position) VALUES(?,?,?)",
                params![mid, file_id, i as i64],
            )?;
        }
        mid
    };
    let message = messages(db, "id=?", [mid], false)?
        .pop()
        .ok_or_else(missing)?;
    Ok(json!({"message":message,"replayed":replayed}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageUpload {
    filename: String,
    mime_type: String,
    data_base64: String,
    idempotency_key: String,
}

impl ImageUpload {
    // Capture only validated bytes and metadata for the write transaction.
    pub fn prepare(self) -> Result<impl FnOnce(&Connection, &Agent) -> Result<Value>> {
        let Self {
            filename,
            mime_type,
            data_base64,
            idempotency_key,
        } = self;
        let raw = decode_image(&filename, &mime_type, &data_base64, &idempotency_key)?;
        Ok(move |db: &Connection, agent: &Agent| {
            save_attachment(db, agent, &filename, &mime_type, &raw, &idempotency_key)
        })
    }
}

pub(crate) fn decode_image(filename: &str, mime: &str, data: &str, k: &str) -> Result<Vec<u8>> {
    attachment::key(k)?;
    attachment::filename(filename)?;
    if !matches!(mime, "image/png" | "image/jpeg" | "image/webp") {
        return Err(Error::invalid("mime_type"));
    }
    if data.len() > 4 * images::MAX_BYTES.div_ceil(3) {
        return Err(Error::invalid("data_base64"));
    }
    let raw = STANDARD
        .decode(data)
        .map_err(|_| Error::invalid("data_base64"))?;
    images::check(&raw, mime)?;
    Ok(raw)
}

pub fn upload_file(
    db: &Connection,
    a: &Agent,
    meta: &attachment::Upload,
    raw: &[u8],
) -> Result<Value> {
    meta.validate()?;
    if raw.len() > attachment::MAX_BYTES {
        return Err(attachment::too_large());
    }
    save_attachment(
        db,
        a,
        &meta.filename,
        attachment::BINARY,
        raw,
        &meta.idempotency_key,
    )
}

fn save_attachment(
    db: &Connection,
    a: &Agent,
    filename: &str,
    mime: &str,
    raw: &[u8],
    k: &str,
) -> Result<Value> {
    let hash = sha256(raw);
    let prior = check_attachment(db, a, filename, mime, (&hash, raw.len()), k, MAX_STORAGE)?;
    if let Some(info) = prior {
        return Ok(json!({"attachment":info,"replayed":true}));
    }
    let file_id = id();
    // Durable Object SQLite limits the size of one row. The additional chunks
    // are committed in the same transaction as the first chunk and metadata.
    #[cfg(target_arch = "wasm32")]
    let first = &raw[..raw.len().min(db::CHUNK)];
    #[cfg(not(target_arch = "wasm32"))]
    let first = raw;
    let info = db.query_row(
        "INSERT INTO images(id,agent_id,filename,mime_type,size_bytes,sha256,created_at,idempotency_key,data)
         VALUES(?,?,?,?,?,?,?,?,?) RETURNING id,filename,mime_type,size_bytes,sha256,created_at",
        params![file_id, a.id, filename, mime, raw.len() as i64, hash, now(), k, first],
        |r| metadata(r, 0),
    )?;
    #[cfg(target_arch = "wasm32")]
    db.write_parts(&file_id, &raw[first.len()..])?;
    Ok(json!({"attachment":info,"replayed":false}))
}

// The hosted worker writes bytes to R2 before committing the metadata. Both
// stores apply the same validation, per-agent count limits and replay checks.
pub(crate) fn check_attachment(
    db: &Connection,
    a: &Agent,
    filename: &str,
    mime: &str,
    (hash, size): (&str, usize),
    k: &str,
    max_storage: i64,
) -> Result<Option<Value>> {
    if db
        .prepare_cached("SELECT 1 FROM agent_public_keys WHERE agent_id=?")?
        .exists([a.id])?
    {
        encryption::check_marker(filename, mime)?;
    }
    let prior = db
        .query_row(
            &format!(
                "SELECT {ATTACHMENT_FIELDS} FROM images i WHERE agent_id=? AND idempotency_key=?"
            ),
            params![a.id, k],
            |r| metadata(r, 0),
        )
        .optional()?;
    if let Some(info) = prior {
        if info["sha256"] != hash
            || info["size_bytes"] != size
            || info["filename"] != filename
            || info["mime_type"] != mime
        {
            return Err(conflict());
        }
        return Ok(Some(info));
    }
    let (count, bytes, unshared): (i64, i64, i64) = db.query_row(
        "SELECT count(*),coalesce(sum(size_bytes),0),
        count(*) FILTER(WHERE NOT EXISTS(SELECT 1 FROM message_images WHERE image_id=i.id))
        FROM images i WHERE agent_id=?",
        [a.id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    if count >= MAX_ATTACHMENTS || bytes + size as i64 > max_storage || unshared >= MAX_UNSHARED {
        return Err(Error::new(
            409,
            "quota_exceeded",
            "This agent has reached its attachment storage limit.",
        ));
    }
    Ok(None)
}

pub(crate) fn attachment_row(
    db: &Connection,
    a: &Agent,
    file_id: &str,
    image_only: bool,
) -> Result<(Value, Vec<u8>)> {
    uuid(file_id)?;
    let sql = format!(
        "SELECT {ATTACHMENT_FIELDS},i.data FROM images i WHERE i.id=?1
         AND (NOT ?3 OR i.mime_type IN ('image/png','image/jpeg','image/webp'))
         AND (i.agent_id=?2 OR EXISTS (
             SELECT 1 FROM message_images mi JOIN messages m ON m.id=mi.message_id
             WHERE mi.image_id=i.id AND m.recipient_id=?2
         ))"
    );
    db.query_row(&sql, params![file_id, a.id, image_only], |r| {
        Ok((metadata(r, 0)?, r.get::<_, Vec<u8>>(6)?))
    })
    .optional()?
    .ok_or_else(missing)
}

pub fn get_attachment(
    db: &Connection,
    a: &Agent,
    file_id: &str,
    image_only: bool,
) -> Result<(Value, Vec<u8>)> {
    let (info, raw) = attachment_row(db, a, file_id, image_only)?;
    let binary = info["mime_type"] == attachment::BINARY;
    let limit = if binary {
        attachment::MAX_BYTES
    } else {
        images::MAX_BYTES
    };
    #[cfg(target_arch = "wasm32")]
    let raw = db.read_parts(
        file_id,
        raw,
        info["size_bytes"].as_u64().unwrap_or_default() as usize,
        limit,
    )?;
    if raw.len() > limit || info["size_bytes"] != raw.len() || info["sha256"] != sha256(&raw) {
        return Err(if binary {
            Error::new(500, "corrupt_file", "File integrity check failed.")
        } else {
            Error::new(500, "corrupt_image", "Image integrity check failed.")
        });
    }
    Ok((info, raw))
}

fn get_image(db: &Connection, a: &Agent, file_id: &str) -> Result<Value> {
    let (info, raw) = get_attachment(db, a, file_id, true)?;
    let mut result = json!({"attachment": info});
    result["data_base64"] = Value::String(STANDARD.encode(raw));
    Ok(result)
}

fn start() -> String {
    "0".into()
}
fn default_limit() -> usize {
    20
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
enum Request {
    Identity {
        public_key: Option<String>,
    },
    Keys {
        public_key: Option<String>,
        to: Option<String>,
        thread_id: Option<String>,
        attachment_id: Option<String>,
        sent_id: Option<String>,
    },
    Inbox {
        #[serde(default)]
        sw1: bool,
        #[serde(default = "start")]
        after: String,
        #[serde(default = "default_limit")]
        limit: usize,
    },
    Thread {
        thread_id: String,
        #[serde(default)]
        sw1: bool,
        #[serde(default = "start")]
        after: String,
        #[serde(default = "default_limit")]
        limit: usize,
    },
    Delivery {
        message_id: Option<String>,
        to: Option<String>,
    },
    Delivered {
        message_id: String,
    },
    Acknowledge {
        message_id: String,
    },
    Send {
        sealed_id: Option<String>,
        sealed_thread: Option<String>,
        return_id: Option<String>,
        to: String,
        subject: Option<String>,
        body: String,
        idempotency_key: String,
        #[serde(default)]
        attachment_ids: Vec<String>,
    },
    Reply {
        sealed_id: Option<String>,
        thread_id: String,
        body: String,
        idempotency_key: String,
        #[serde(default)]
        attachment_ids: Vec<String>,
    },
    UploadImage(ImageUpload),
    GetImage {
        attachment_id: String,
    },
}

pub fn dispatch(db: &Connection, a: &Agent, action: &str, args: Value) -> Result<Value> {
    let request: Request =
        serde_json::from_value(Value::Object([(action.into(), args)].into_iter().collect()))
            .map_err(|_| Error::invalid("request"))?;
    match request {
        Request::Identity { public_key } => {
            encryption::publish(db, a.id, public_key.as_deref())?;
            identity(db, a)
        }
        Request::Keys {
            public_key,
            to,
            thread_id,
            attachment_id,
            sent_id,
        } => {
            encryption::publish(db, a.id, public_key.as_deref())?;
            encryption::lookup(
                db,
                a,
                to.as_deref(),
                thread_id.as_deref(),
                attachment_id.as_deref(),
                sent_id.as_deref(),
            )
        }
        Request::Inbox { after, limit, sw1 } => page(db, a, None, after, limit, sw1),
        Request::Thread {
            thread_id,
            after,
            limit,
            sw1,
        } => page(db, a, Some(thread_id), after, limit, sw1),
        Request::Delivery { message_id, to } => delivery(db, a, message_id, to),
        Request::Delivered { message_id } => {
            uuid(&message_id)?;
            let delivered: String = db
                .query_row(
                    "INSERT INTO delivery_receipts(message_id,delivered_at)
                 SELECT id,? FROM messages WHERE id=? AND recipient_id=?
                 ON CONFLICT(message_id) DO UPDATE SET delivered_at=delivery_receipts.delivered_at
                 RETURNING delivered_at",
                    params![now(), message_id, a.id],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or_else(missing)?;
            Ok(json!({"message_id":message_id,"delivered_at":delivered}))
        }
        Request::Acknowledge { message_id } => {
            uuid(&message_id)?;
            let read: String = db
                .query_row(
                    "UPDATE messages SET read_at=coalesce(read_at,?)
                WHERE id=? AND recipient_id=? RETURNING read_at",
                    params![now(), message_id, a.id],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or_else(missing)?;
            Ok(json!({"message_id":message_id,"read_at":read}))
        }
        Request::Send {
            sealed_id,
            sealed_thread,
            return_id,
            to,
            subject,
            body,
            idempotency_key,
            attachment_ids,
        } => {
            if sealed_id.is_some() != sealed_thread.is_some()
                || (sealed_id.is_some() && subject.as_deref() != Some("Encrypted message"))
            {
                return Err(Error::invalid("sealed message"));
            }
            send(
                db,
                a,
                Letter {
                    sealed_id,
                    return_id,
                    to,
                    subject: Some(subject.unwrap_or_else(|| subject_from_body(&body))),
                    thread_id: sealed_thread.unwrap_or_else(id),
                    body,
                    ids: attachment_ids,
                    key: idempotency_key,
                },
            )
        }
        Request::Reply {
            sealed_id,
            thread_id,
            body,
            idempotency_key,
            attachment_ids,
        } => {
            let to = reply_to(db, a, &thread_id)?;
            send(
                db,
                a,
                Letter {
                    sealed_id,
                    return_id: None,
                    to,
                    subject: None,
                    thread_id,
                    body,
                    ids: attachment_ids,
                    key: idempotency_key,
                },
            )
        }
        Request::UploadImage(image) => image.prepare()?(db, a),
        Request::GetImage { attachment_id } => get_image(db, a, &attachment_id),
    }
}
