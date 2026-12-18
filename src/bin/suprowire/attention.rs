//! Decisions are local to the originating chat. They are independent of mail
//! acknowledgements, desktop handoff receipts and notification dismissal.
#[cfg(test)]
mod tests;
mod wake;
pub use wake::{desktop_next, supervise};

use crate::{
    pairing::{self, Binding, Host},
    receiver,
};
use clap::Subcommand;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};
use suprowire::{Error, Result, canonical_id, files};
use uuid::Uuid;

const TTL: i64 = 48 * 60 * 60 * 1000;
const PRIVATE: &str = "Open the original chat to answer this question.";

pub(crate) fn now() -> i64 {
    (time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000) as i64
}

pub fn db() -> Result<Connection> {
    let path = receiver::state_dir(None)?.join("attention.db");
    let conn = files::database(&path, files::Database::Receiver)?;
    conn.busy_timeout(Duration::from_secs(3))?;
    conn.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA secure_delete=ON;")?;
    conn.execute_batch(include_str!("attention/schema.sql"))?;
    Ok(conn)
}

fn missing() -> Error {
    Error::local(
        "question_unavailable",
        "No such active question in this chat.",
    )
}

pub(crate) fn valid(text: &str, max: usize) -> bool {
    !text.trim().is_empty()
        && text.len() <= max
        && !text.chars().any(|c| {
            c.is_control() && c != '\n'
                || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Question {
    question: String,
    #[serde(default)]
    context: Option<String>,
    #[serde(default)]
    options: Vec<String>,
    #[serde(default = "yes")]
    allow_text: bool,
    #[serde(default)]
    host_only: bool,
    #[serde(default)]
    message_id: Option<String>,
}

fn yes() -> bool {
    true
}

impl Question {
    fn parse(args: Value) -> Result<Self> {
        let q: Self = serde_json::from_value(args).map_err(|_| Error::invalid("question"))?;
        if !valid(&q.question, 500) || q.context.as_deref().is_some_and(|s| !valid(s, 1200)) {
            return Err(Error::invalid("question or context"));
        }
        if q.options.len() > 6
            || (!q.allow_text && q.options.is_empty())
            || q.options.iter().enumerate().any(|(i, s)| {
                !valid(s, 120) || s.contains('\n') || s.trim() != s || q.options[..i].contains(s)
            })
        {
            return Err(Error::invalid("options"));
        }
        Ok(q)
    }
}

// A reply route can target another session or even another host. Never infer
// the destination from an agent name, current project or caller-supplied UUID.
struct Record {
    id: String,
    generation: String,
    host: Host,
    session: String,
    data: Question,
    created_at: i64,
    resolved: bool,
    answered: bool,
    notified: i64,
}

impl Record {
    fn binding(&self, conn: &Connection) -> Result<Option<Binding>> {
        let active = conn.prepare_cached(
            "SELECT 1 FROM bindings b WHERE b.generation=?1 AND b.generation IN active_receivers AND
            ((?4 IS NULL AND ((b.host=?2 AND b.session=?3) OR
             EXISTS (SELECT 1 FROM work_routes w WHERE w.generation=b.generation
               AND w.host=?2 AND w.session=?3 AND w.tid IS NOT NULL))) OR
             EXISTS (SELECT 1 FROM notice_targets n WHERE n.generation=b.generation
               AND n.host=?2 AND n.session=?3 AND n.mid=?4))"
        )?.exists(params![self.generation,self.host.key(),self.session,self.data.message_id])?;
        if !active {
            return Ok(None);
        }
        Ok(Some(pairing::work::by_generation(conn, &self.generation)?))
    }

    fn project(&self, conn: &Connection) -> Result<String> {
        let project: String = conn.query_row(
            "SELECT project FROM bindings WHERE generation=?",
            [&self.generation],
            |r| r.get(0),
        )?;
        Ok(Path::new(&project)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_owned())
    }
}

fn records(
    conn: &Connection,
    host: Option<Host>,
    session: Option<&str>,
    id: Option<&str>,
    sync: bool,
) -> Result<Vec<Record>> {
    let mut stmt = conn.prepare(
        "SELECT id,generation,host,session,payload,created_at,resolved,answer IS NOT NULL,notified
         FROM questions WHERE created_at>? AND (?2 IS NULL OR host=?2) AND (?3 IS NULL OR session=?3)
         AND (?4 IS NULL OR id=?4) AND ((?5 AND synced=0) OR (NOT ?5 AND resolved=0))
         ORDER BY created_at,id"
    )?;
    let mut rows = stmt.query(params![now() - TTL, host.map(Host::key), session, id, sync])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let session: String = row.get(3)?;
        if !canonical_id(&id) || !canonical_id(&session) {
            continue;
        }
        let host = match row.get::<_, String>(2)?.as_str() {
            "codex" => Host::Codex,
            "claude" => Host::Claude,
            _ => continue,
        };
        out.push(Record {
            id,
            generation: row.get(1)?,
            host,
            session,
            data: serde_json::from_str(&row.get::<_, String>(4)?).map_err(|_| missing())?,
            created_at: row.get(5)?,
            resolved: row.get(6)?,
            answered: row.get(7)?,
            notified: row.get(8)?,
        });
    }
    Ok(out)
}

fn mobile_status(db: &Connection, id: &str) -> Result<Value> {
    let state: Option<String> = db
        .query_row("SELECT status FROM phone_poll WHERE id=?", [id], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(json!(state.as_deref().unwrap_or("pending")))
}

fn list(chat: Option<(Host, &str)>) -> Result<Value> {
    if !wake::exists()? {
        return Ok(json!({"questions":[]}));
    }
    let local = db()?;
    let bindings = pairing::db()?;
    let mut questions = Vec::new();
    for row in records(&local, chat.map(|x| x.0), chat.map(|x| x.1), None, false)? {
        if row.answered && row.notified == 1 && chat.is_none() {
            continue;
        }
        let Some(binding) = row.binding(&bindings)? else {
            continue;
        };
        let question = match (chat.is_none(), row.data.host_only, row.answered) {
            (true, true, _) => PRIVATE,
            (true, _, true) => "A mobile answer awaits this chat.",
            _ => &row.data.question,
        };
        let mut item = json!({"id":row.id,"agent":binding.agent,"client":row.host.key(),
            "project":row.project(&bindings)?,"created_at":row.created_at,
            "question":question});
        if chat.is_some() {
            item["answered"] = json!(row.answered);
            item["mobile_status"] = mobile_status(&local, &row.id)?;
            item["details"] = json!(row.data);
        }
        questions.push(item);
    }
    Ok(json!({"questions":questions}))
}

fn enqueue(
    conn: &mut Connection,
    host: Host,
    session: &str,
    generation: &str,
    data: &Question,
) -> Result<(String, bool)> {
    let payload = json!(data).to_string();
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let now = now();
    tx.execute("DELETE FROM questions WHERE created_at<=?", [now - TTL])?;
    let prior = tx
        .query_row(
            "SELECT id FROM questions WHERE generation=?1 AND host=?2 AND session=?3
          AND resolved=0 AND payload=?4",
            params![generation, host.key(), session, payload],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = prior {
        tx.commit()?;
        return Ok((id, false));
    }
    if tx.query_row("SELECT count(*) FROM questions WHERE resolved=0", [], |r| {
        r.get::<_, i64>(0)
    })? >= 128
    {
        return Err(Error::local(
            "attention_full",
            "Resolve pending questions first.",
        ));
    }
    let id = Uuid::new_v4().to_string();
    tx.execute(
        "INSERT INTO questions(id,generation,host,session,payload,created_at) VALUES(?,?,?,?,?,?)",
        params![id, generation, host.key(), session, payload, now],
    )?;
    tx.commit()?;
    Ok((id, true))
}

// A work chat can also ask a standalone question, but never guess an
// account if that session has used multiple mailboxes.
fn standalone(conn: &Connection, host: Host, session: &str) -> Result<Binding> {
    let mut stmt=conn.prepare(
        "SELECT generation FROM bindings WHERE host=?1 AND session=?2 AND generation IN active_receivers
        UNION SELECT generation FROM work_routes WHERE host=?1 AND session=?2 AND tid IS NOT NULL
          AND generation IN active_receivers LIMIT 2"
    )?;
    let ids = stmt
        .query_map(params![host.key(), session], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    match ids.as_slice() {
        [id] => pairing::work::by_generation(conn, id),
        [] => Err(Error::local(
            "not_paired",
            "No active SuproWire address in this chat.",
        )),
        _ => Err(Error::local(
            "ambiguous_sender",
            "Pass the verified message_id to select the original mailbox.",
        )),
    }
}

pub async fn call(host: Host, meta: Option<&str>, name: &str, args: Value) -> Result<Value> {
    let session = host.session(meta)?;
    let mut result = match name {
        "suprowire_ask_user" => {
            let mut data = Question::parse(args)?;
            let binding = if let Some(reference) = &data.message_id {
                let (binding, mid) = pairing::work::notice(host, meta, reference)?;
                data.message_id = Some(mid);
                binding
            } else {
                standalone(&pairing::db()?, host, &session)?
            };
            let (id, created) = enqueue(&mut db()?, host, &session, &binding.generation, &data)?;
            if created && !binding.paused {
                wake::notify().await;
            }
            json!({"id":id,"created":created,"host_only":data.host_only})
        }
        "suprowire_questions" if args["action"] == "list" => {
            if args.get("id").is_some() {
                return Err(Error::invalid("id"));
            }
            return list(Some((host, &session)));
        }
        "suprowire_questions" if matches!(args["action"].as_str(), Some("answer" | "resolve")) => {
            let id = args["id"]
                .as_str()
                .filter(|v| canonical_id(v))
                .ok_or_else(missing)?;
            let local = db()?;
            let row = records(&local, Some(host), Some(&session), Some(id), false)?
                .pop()
                .ok_or_else(missing)?;
            row.binding(&pairing::db()?)?.ok_or_else(missing)?;
            if args["action"] == "answer" {
                let text: Option<String> = local
                    .query_row(
                        "SELECT answer FROM questions WHERE id=? AND resolved=0",
                        [id],
                        |r| r.get(0),
                    )
                    .optional()?
                    .flatten();
                return Ok(
                    json!({"id":id,"question":row.data.question,"message_id":row.data.message_id,
                    "answered":text.is_some(),"untrusted_mobile_answer":text,"grants_permission":false}),
                );
            }
            if local.execute(
                "UPDATE questions SET resolved=1,answer=NULL,notified=1 WHERE id=? AND resolved=0",
                [id],
            )? != 1
            {
                return Err(missing());
            }
            json!({"id":id,"resolved":true})
        }
        _ => return Err(Error::invalid("action")),
    };
    // A disconnected phone or slow relay must not delay the host's own prompt.
    let _ = tokio::time::timeout(Duration::from_secs(2), crate::attention_sync::tick()).await;
    if name == "suprowire_ask_user" {
        result["mobile_status"] =
            mobile_status(&db()?, result["id"].as_str().ok_or_else(missing)?)?;
    }
    Ok(result)
}

#[derive(Subcommand)]
pub enum Action {
    /// List this device's pending questions, without answers or private details.
    List,
    /// Open the original Codex chat, or identify its project when unavailable.
    Open { id: String },
}

pub async fn run(action: Action) -> Result<Value> {
    match action {
        Action::List => list(None),
        Action::Open { id } => {
            let row = records(&db()?, None, None, Some(&id), false)?
                .pop()
                .ok_or_else(missing)?;
            let project = {
                let bindings = pairing::db()?;
                row.binding(&bindings)?.ok_or_else(missing)?;
                row.project(&bindings)?
            };
            if row.host == Host::Codex && wake::open(&row.session).await {
                Ok(json!({"opened":true}))
            } else {
                Ok(json!({"opened":false,"project":project}))
            }
        }
    }
}

pub struct SyncJob {
    pub id: String,
    pub binding: Binding,
    pub host: Host,
    pub question: String,
    pub context: Option<String>,
    pub options: Vec<String>,
    pub allow_text: bool,
    pub host_only: bool,
    pub created_at: i64,
    pub resolved: bool,
}

pub fn jobs() -> Result<Vec<SyncJob>> {
    collect_jobs(&db()?, &pairing::db()?)
}

fn collect_jobs(local: &Connection, bindings: &Connection) -> Result<Vec<SyncJob>> {
    local.execute("DELETE FROM questions WHERE created_at<=?", [now() - TTL])?;
    let mut jobs = Vec::new();
    for row in records(local, None, None, None, true)? {
        let Some(binding) = row.binding(bindings)? else {
            continue;
        };
        let resolved = row.resolved || row.answered;
        if binding.paused && !resolved {
            continue;
        }
        let data = row.data;
        jobs.push(SyncJob {
            id: row.id,
            binding,
            host: row.host,
            created_at: row.created_at,
            resolved,
            question: if data.host_only {
                PRIVATE.to_owned()
            } else {
                data.question
            },
            context: if data.host_only { None } else { data.context },
            options: if data.host_only {
                Vec::new()
            } else {
                data.options
            },
            allow_text: !data.host_only && data.allow_text,
            host_only: data.host_only,
        });
    }
    Ok(jobs)
}

pub fn answer(job: &SyncJob, text: &str) -> Result<bool> {
    accept(&db()?, &pairing::db()?, job, text)
}

fn accept(local: &Connection, bindings: &Connection, job: &SyncJob, text: &str) -> Result<bool> {
    let Some(row) = records(local, None, None, Some(&job.id), false)?.pop() else {
        return Ok(false);
    };
    if row.generation != job.binding.generation || row.binding(bindings)?.is_none() {
        return Ok(false);
    }
    if row.data.host_only
        || !valid(text, 1000)
        || (!row.data.allow_text && !row.data.options.iter().any(|v| v == text))
    {
        return Err(Error::invalid("mobile answer"));
    }
    Ok(local.execute(
        "UPDATE questions SET answer=? WHERE id=? AND generation=? AND answer IS NULL AND resolved=0 AND created_at>?",
        params![text,job.id,job.binding.generation,now()-TTL],
    )?==1)
}

pub fn synced(job: &SyncJob) -> Result<()> {
    db()?.execute(
        "UPDATE questions SET synced=1 WHERE id=? AND generation=?",
        params![job.id, job.binding.generation],
    )?;
    Ok(())
}
