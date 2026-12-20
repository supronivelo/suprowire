//! Direct delivery only. Work routes and Desktop use the shared pending queue.
use super::{
    Binding, Connection, Host, MAX_CODE, OptionalExtension, TransactionBehavior, db, params,
    stopped,
};
use crate::receiver::{self, worker::Writes};
use serde_json::Value;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};
use suprowire::{Result, canonical_id, files};

/// Reserve small ranges at receiver startup and refill ahead of demand. Other
/// clients still allocate with AUTOINCREMENT. Unused numbers are never reused,
/// even if the process dies before the mapping is saved.
pub(crate) struct Codes {
    reader: Connection,
    ready: Arc<Mutex<VecDeque<i64>>>,
    last: Option<(String, Option<i64>)>,
}

const BLOCK: i64 = 16;

fn reserve(conn: &mut Connection) -> Result<std::ops::RangeInclusive<i64>> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute(
        "INSERT INTO sqlite_sequence(name,seq) SELECT 'notice_refs',0
         WHERE NOT EXISTS (SELECT 1 FROM sqlite_sequence WHERE name='notice_refs')",
        [],
    )?;
    let last: i64 = tx.query_row(
        "SELECT seq FROM sqlite_sequence WHERE name='notice_refs'",
        [],
        |r| r.get(0),
    )?;
    let mut start = last.saturating_add(1);
    // Keep converted six-digit codes unambiguous, also at a block boundary.
    if start <= 999_999
        && start.saturating_add(BLOCK - 1) >= 100_000
        && tx
            .prepare("SELECT 1 FROM sqlite_schema WHERE name='legacy_notice_refs'")?
            .exists([])?
    {
        start = 1_000_000;
    }
    let end = start.saturating_add(BLOCK - 1).min(MAX_CODE);
    tx.execute(
        "UPDATE sqlite_sequence SET seq=? WHERE name='notice_refs' AND seq<?",
        [end, end],
    )?;
    tx.commit()?;
    Ok(start..=end)
}

impl Codes {
    pub(crate) fn open() -> Result<Self> {
        let mut reader = db()?;
        let ready = reserve(&mut reader)?.collect();
        Ok(Self {
            reader,
            ready: Arc::new(Mutex::new(ready)),
            last: None,
        })
    }

    async fn next(&mut self, mid: &str, writes: &Writes) -> Result<Option<i64>> {
        // A refused host submission can retry before its mapping commits.
        if let Some((id, tag)) = &self.last
            && id == mid
        {
            return Ok(*tag);
        }
        let (tag, refill) = {
            let mut codes = self.ready.lock().unwrap();
            (codes.pop_front(), codes.len() == 4)
        };
        self.last = Some((mid.to_owned(), tag));
        if refill {
            let pool = self.ready.clone();
            writes
                .save(move || {
                    let block = reserve(&mut db()?)?;
                    pool.lock().unwrap().extend(block);
                    Ok(())
                })
                .await?;
        }
        // During a long outage a full UUID is a valid, unambiguous reference.
        Ok(tag)
    }
}

// A second process can open the notice as soon as the host sees it, even
// while the bindings writer is stalled. Only IDs go to private tmpfs. Never
// let an old, paused or moved destination use an in-flight reference.
fn runtime() -> Result<Option<Connection>> {
    let dir = receiver::state_dir(None)?;
    let Some(ram) = receiver::live::ram(&dir) else {
        return Ok(None);
    };
    let conn = files::database(&ram.join("notices.db"), files::Database::Private)?;
    conn.execute_batch(
        "PRAGMA trusted_schema=OFF;
         CREATE TABLE IF NOT EXISTS publishing(
            generation TEXT, mid TEXT, tid TEXT, seq INTEGER, tag INTEGER UNIQUE,
            created INTEGER DEFAULT (unixepoch()), PRIMARY KEY(generation,mid));",
    )?;
    Ok(Some(conn))
}

pub(crate) struct Publishing {
    pub generation: String,
    pub mid: String,
    pub tid: String,
    pub seq: i64,
}

pub(crate) fn publishing(
    conn: &Connection,
    host: Host,
    session: &str,
    id: &str,
) -> Result<Option<Publishing>> {
    let Some(ram) = runtime()? else {
        return Ok(None);
    };
    let Some(generation) = conn
        .query_row(
            "SELECT generation FROM bindings WHERE host=? AND session=?",
            params![host.key(), session],
            |row| row.get::<_, String>(0),
        )
        .optional()?
    else {
        return Ok(None);
    };
    let Some(item) = ram
        .query_row(
            "SELECT mid,tid,seq FROM publishing WHERE generation=? AND (tag=? OR mid=?)",
            params![generation, super::tag(id), id],
            |r| {
                Ok(Publishing {
                    generation: generation.clone(),
                    mid: r.get(0)?,
                    tid: r.get(1)?,
                    seq: r.get(2)?,
                })
            },
        )
        .optional()?
    else {
        return Ok(None);
    };
    if !canonical_id(&item.mid)
        || !canonical_id(&item.tid)
        || item.seq <= 0
        || preferences(conn, host, session, &generation, &item.tid)?.is_none()
    {
        return Ok(None);
    }
    Ok(Some(item))
}

/// Check the live main destination without first inserting a notice. A local
/// work route always wins, even if the remote page omitted its return ID.
fn preferences(
    conn: &Connection,
    host: Host,
    session: &str,
    generation: &str,
    tid: &str,
) -> Result<Option<bool>> {
    Ok(conn.query_row(
        "SELECT NOT EXISTS(SELECT 1 FROM hidden_previews WHERE host=?1 AND session=?2)
         FROM bindings JOIN active_receivers USING(generation) LEFT JOIN chat_state USING(generation)
         WHERE host=?1 AND session=?2 AND generation=?3 AND coalesce(paused_until,0)<=unixepoch()
         AND NOT EXISTS(SELECT 1 FROM work_routes WHERE generation=?3 AND tid=?4)",
        params![host.key(), session, generation, tid], |row| row.get(0),
    ).optional()?)
}

/// A direct submission carries the verified thread in memory. An archive
/// refusal can arrive before another process can see its short code. Recheck
/// the live destination and any acknowledgement in one read snapshot.
pub(crate) fn can_restore(binding: &Binding, mid: &str, tid: &str, session: &str) -> Result<bool> {
    if binding.host != Host::Codex || binding.session != session {
        return Ok(false);
    }
    let mut conn = db()?;
    let tx = conn.transaction()?;
    Ok(preferences(&tx, Host::Codex, session, &binding.generation, tid)?.is_some()
        && !tx.prepare(
            "SELECT 1 FROM notice_handoffs WHERE generation=?1 AND mid=?2 AND acknowledged=1
             UNION ALL SELECT 1 FROM notices WHERE generation=?1 AND mid=?2 AND tid<>?3"
        )?.exists(params![binding.generation, mid, tid])?)
}

pub(crate) async fn direct(
    binding: &Binding,
    item: &Value,
    codes: &mut Codes,
    writes: &Writes,
) -> Result<String> {
    let mid = item["id"]
        .as_str()
        .filter(|s| canonical_id(s))
        .ok_or_else(crate::client::bad_response)?;
    let tid = item["thread_id"]
        .as_str()
        .filter(|s| canonical_id(s))
        .ok_or_else(crate::client::bad_response)?;
    let seq = item["sequence"]
        .as_i64()
        .ok_or_else(crate::client::bad_response)?;
    let existing = codes
        .reader
        .query_row(
            "SELECT tag FROM notice_refs WHERE generation=? AND mid=?",
            params![binding.generation, mid],
            |row| row.get::<_, i64>(0),
        )
        .optional()?;
    let tag = match existing {
        Some(tag) => Some(tag),
        None => codes.next(mid, writes).await?,
    };
    let code = tag
        .filter(|tag| *tag <= MAX_CODE)
        .map_or_else(|| mid.to_owned(), |tag| format!("#{tag}"));
    if existing.is_none() {
        preferences(
            &codes.reader,
            binding.host,
            &binding.session,
            &binding.generation,
            tid,
        )?
        .ok_or_else(stopped)?;
        let generation = binding.generation.clone();
        let mid = mid.to_owned();
        let tid = tid.to_owned();
        if let Some(ram) = runtime()? {
            ram.execute("DELETE FROM publishing WHERE created<unixepoch()-86400", [])?;
            ram.execute(
                "INSERT OR REPLACE INTO publishing(generation,mid,tid,seq,tag) VALUES(?,?,?,?,?)",
                params![generation, mid, tid, seq, tag],
            )?;
        }
        // Queue before the host can use the code. The writer also orders
        // subsequent queue IDs and receipts behind this transaction.
        writes
            .save(move || {
                let mut conn = db()?;
                let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
                let inserted = tx.execute(
                    "INSERT INTO notices(generation,mid,tid,seq)
                 SELECT generation,?1,?2,?3 FROM bindings WHERE generation=?4
                 AND NOT EXISTS(SELECT 1 FROM work_routes WHERE generation=?4 AND tid=?2)
                 ON CONFLICT(generation,mid) DO UPDATE SET seq=excluded.seq",
                    params![mid, tid, seq, generation],
                )?;
                if inserted != 0
                    && let Some(tag) = tag
                {
                    tx.execute(
                        "INSERT INTO notice_refs(tag,generation,mid) VALUES(?,?,?)
                     ON CONFLICT(generation,mid) DO NOTHING",
                        params![tag, generation, mid],
                    )?;
                }
                tx.commit()?;
                if let Ok(Some(ram)) = runtime() {
                    let _ = ram.execute(
                        "DELETE FROM publishing WHERE generation=? AND mid=?",
                        params![generation, mid],
                    );
                }
                Ok(())
            })
            .await?;
    }
    // The writer can apply backpressure during a prolonged outage. Check
    // the destination and current preview preference after the last await.
    let enabled = preferences(
        &codes.reader,
        binding.host,
        &binding.session,
        &binding.generation,
        tid,
    )?
    .ok_or_else(stopped)?;
    let delivery = super::Delivery {
        generation: &binding.generation,
        mid,
        host: binding.host,
        session: &binding.session,
    };
    let dir = receiver::state_dir(None)?;
    Ok(delivery.format(
        &dir,
        Some(item),
        enabled,
        binding.host == Host::Codex,
        &code,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reservations_do_not_collide_with_legacy_codes_or_other_clients() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE notice_refs(tag INTEGER PRIMARY KEY AUTOINCREMENT, mid TEXT);
             CREATE TABLE legacy_notice_refs(tag TEXT);
             INSERT INTO notice_refs VALUES(99984,'earlier');",
        )
        .unwrap();
        // A 16-code block from 99985 would end at the first six-digit code.
        assert_eq!(reserve(&mut db).unwrap(), 1_000_000..=1_000_015);
        db.execute("INSERT INTO notice_refs(mid) VALUES('other client')", [])
            .unwrap();
        assert_eq!(db.last_insert_rowid(), 1_000_016);
        db.execute("INSERT INTO notice_refs VALUES(1000001,'late commit')", [])
            .unwrap();
        assert_eq!(*reserve(&mut db).unwrap().start(), 1_000_017);
        db.execute(
            "UPDATE sqlite_sequence SET seq=? WHERE name='notice_refs'",
            [MAX_CODE],
        )
        .unwrap();
        assert!(reserve(&mut db).unwrap().is_empty());
    }
}
