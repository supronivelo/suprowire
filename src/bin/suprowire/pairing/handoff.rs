//! A local read and a host queue receipt can race in either order. Both
//! refer to the exact original destination. Neither one implies the other.
use super::{Binding, db};
use crate::{codex_check, receiver};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use sha2::{Digest, Sha256};
use suprowire::{Result, canonical_id};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

// Only a successful acknowledgement from the destination chat counts.
// A preview, an external read_at, or an already_read lookup is insufficient.
pub(super) fn acknowledged(
    conn: &Connection,
    generation: &str,
    mid: &str,
    host: &str,
    session: &str,
    ack: &Value,
) -> Result<()> {
    if ack["message_id"] != mid
        || !ack["read_at"]
            .as_str()
            .is_some_and(|s| s.len() <= 64 && OffsetDateTime::parse(s, &Rfc3339).is_ok())
    {
        return Err(crate::client::bad_response());
    }
    // A local failure after a successful server ACK must not make a sender
    // retry a reply or prevent the receiving agent from continuing its work.
    if let Err(e) = record_read(conn, generation, mid, host, session) {
        eprintln!("SuproWire could not record the local read receipt: {e}");
    }
    Ok(())
}

fn record_read(
    conn: &Connection,
    generation: &str,
    mid: &str,
    host: &str,
    session: &str,
) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    let recorded = tx.execute(
        "INSERT INTO notice_handoffs(generation,mid,host,session,acknowledged)
         SELECT generation,mid,host,session,1 FROM notice_targets
         WHERE generation=? AND mid=? AND host=? AND session=?
         ON CONFLICT(generation,mid) DO UPDATE SET acknowledged=1,check_at=NULL
         WHERE host=excluded.host AND session=excluded.session",
        params![generation, mid, host, session],
    )?;
    // Atomically win against claim_codex (1 -> 2). Never overwrite an
    // in-flight/uncertain handoff or create a synthetic host receipt.
    if recorded == 1 && host == "codex" {
        tx.execute(
            "UPDATE notices SET desktop_pending=0
              WHERE generation=? AND mid=? AND desktop_pending=1",
            params![generation, mid],
        )?;
        // The chat took over the exact mail whose queue receipt arrived with
        // a --resume warning. Any later route has already removed the receipt.
        tx.execute(
            "UPDATE chat_state SET route='queue_ready'
              WHERE generation=?1 AND route='queue_unverified' AND generation IN active_receivers
                AND EXISTS (SELECT 1 FROM queue_receipts WHERE generation=?1 AND mid=?2 AND session=?3)",
            params![generation, mid, session],
        )?;
    }
    tx.commit()?;
    Ok(())
}

/// Codex accepted this mail into the queue, but a --resume warning leaves
/// its delivery unconfirmed. Keep queue_unverified until the destination chat
/// acknowledges the same mail, which may already have happened.
pub fn receipt(binding: &Binding, mid: &str) -> Result<()> {
    receipt_in(&mut db()?, &binding.generation, mid, &binding.session)
}

fn receipt_in(conn: &mut Connection, generation: &str, mid: &str, session: &str) -> Result<()> {
    // Serialize with a concurrent acknowledgement before reading its result.
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let acknowledged = tx
        .prepare(
            "SELECT 1 FROM notice_handoffs
              WHERE generation=? AND mid=? AND host='codex' AND session=? AND acknowledged=1",
        )?
        .exists(params![generation, mid, session])?;
    // Setting the route supersedes an older receipt of this chat.
    super::route_in(
        &tx,
        generation,
        if acknowledged {
            "queue_ready"
        } else {
            "queue_unverified"
        },
    )?;
    if !acknowledged {
        tx.execute(
            "INSERT INTO queue_receipts(generation,mid,session) VALUES(?,?,?)",
            params![generation, mid, session],
        )?;
    }
    tx.commit()?;
    Ok(())
}

/// A later failure or uncertain handoff must not let an older read restore the route.
pub fn forget_receipt(binding: &Binding) -> Result<()> {
    db()?.execute(
        "DELETE FROM queue_receipts WHERE generation=?",
        [&binding.generation],
    )?;
    Ok(())
}

// The raw acknowledgement tool is only available to a paired main chat.
// A --profile command has no verified local destination.
pub fn direct_ack(binding: &Binding, mid: &str, ack: &Value) -> Result<()> {
    if let Ok(conn) = db() {
        acknowledged(
            &conn,
            &binding.generation,
            mid,
            binding.host.key(),
            &binding.session,
            ack,
        )?;
    }
    Ok(())
}

// The oldest notice in each work chat owns that chat's next check. A
// busy session must neither block other sessions nor let its own mail pass it.
pub(super) fn pending(conn: &Connection, generation: &str) -> Result<Option<(String, String)>> {
    // SQLite takes the other columns from the row with min(seq). Sequence
    // numbers are unique within a mailbox. Legacy rows have no check_at.
    Ok(conn
        .prepare_cached(
            "SELECT mid,session FROM (
             SELECT mid,session,check_at,min(seq) AS first_seq FROM waiting_notices
             WHERE generation=? AND host='codex' AND return_id IS NOT NULL GROUP BY session
         ) WHERE check_at IS NULL OR check_at<=unixepoch() OR check_at>unixepoch()+2
         ORDER BY check_at,first_seq LIMIT 1",
        )?
        .query_row([generation], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?)
}

pub fn defer(binding: &Binding, mid: &str, session: &str) -> Result<bool> {
    defer_in(&db()?, &binding.generation, mid, session)
}

fn defer_in(conn: &Connection, generation: &str, mid: &str, session: &str) -> Result<bool> {
    // Keep the first deadline across probes and restarts. On a backwards
    // clock jump, release rather than hold indefinitely.
    Ok(conn.execute(
        "INSERT INTO notice_handoffs(generation,mid,host,session,check_at)
         SELECT generation,mid,host,session,unixepoch()+2
         FROM waiting_notices WHERE generation=?1 AND mid=?2 AND session=?3
          AND host='codex' AND return_id IS NOT NULL
         ON CONFLICT(generation,mid) DO UPDATE SET check_at=min(deadline,excluded.check_at)
         WHERE session=excluded.session AND host=excluded.host
          AND acknowledged=0 AND deadline>unixepoch() AND deadline<=excluded.deadline",
        params![generation, mid, session],
    )? == 1)
}

// A successful CLI can omit the queue ID. Still distinguish host
// acceptance in this generation from a preflight mapping. This grants no
// cleanup rights and is never treated as a read.
pub fn accepted(binding: &Binding, mid: &str) -> Result<()> {
    db()?.execute(
        "INSERT OR IGNORE INTO notice_handoffs(generation,mid,host,session)
         SELECT generation,mid,host,session FROM notice_targets
         WHERE generation=? AND mid=? AND session=? AND host='codex' AND return_id IS NULL",
        params![binding.generation, mid, binding.session],
    )?;
    Ok(())
}

pub fn queued(
    binding: &Binding,
    mid: &str,
    session: &str,
    submission: &str,
    content: &str,
) -> Result<()> {
    queued_in(
        &db()?,
        &binding.generation,
        mid,
        session,
        submission,
        content,
    )
}

fn queued_in(
    conn: &Connection,
    generation: &str,
    mid: &str,
    session: &str,
    submission: &str,
    content: &str,
) -> Result<()> {
    if !canonical_id(submission) || !canonical_id(session) {
        return Ok(());
    }
    conn.execute(
        "INSERT INTO notice_handoffs(generation,mid,host,session,submission,digest)
         SELECT generation,mid,host,session,?4,?5 FROM notice_targets
         WHERE generation=?1 AND mid=?2 AND session=?3 AND host='codex'
         ON CONFLICT(generation,mid) DO UPDATE SET submission=excluded.submission,
              digest=excluded.digest,check_at=NULL
         WHERE host=excluded.host AND session=excluded.session AND submission IS NULL",
        params![
            generation,
            mid,
            session,
            submission,
            Sha256::digest(content.as_bytes()).as_slice()
        ],
    )?;
    Ok(())
}

pub(super) struct Cleanup {
    generation: String,
    mid: String,
    session: String,
    submission: String,
    digest: Vec<u8>,
}

pub(super) fn next_cleanup(conn: &Connection) -> Result<Option<Cleanup>> {
    Ok(conn
        .query_row(
            "SELECT h.generation,h.mid,h.session,h.submission,h.digest
         FROM notice_handoffs h JOIN notice_targets n USING(generation,mid,host,session)
         WHERE h.host='codex' AND h.acknowledged=1 AND h.submission IS NOT NULL
          AND coalesce(h.check_at,0)<=unixepoch() ORDER BY h.check_at LIMIT 1",
            [],
            |r| {
                Ok(Cleanup {
                    generation: r.get(0)?,
                    mid: r.get(1)?,
                    session: r.get(2)?,
                    submission: r.get(3)?,
                    digest: r.get(4)?,
                })
            },
        )
        .optional()?)
}

impl Cleanup {
    pub(super) async fn run(self) -> Result<()> {
        let done = match receiver::codex_path() {
            Ok(program) => {
                codex_check::remove_notice(&program, &self.session, &self.submission, &self.digest)
                    .await
                    .is_some()
            }
            Err(_) => false,
        };
        self.finish(&db()?, done)
    }

    fn finish(&self, conn: &Connection, done: bool) -> Result<()> {
        // Cleanup is optional. A failure must never requeue, send, or
        // change the original read/delivery receipt. Bound unavailable retries.
        conn.execute(
            "UPDATE notice_handoffs SET attempts=attempts+1,check_at=unixepoch()+5,
              submission=CASE WHEN ?5 OR attempts>=2 THEN NULL ELSE submission END,
              digest=CASE WHEN ?5 OR attempts>=2 THEN NULL ELSE digest END
             WHERE generation=?1 AND mid=?2 AND session=?3 AND submission=?4 AND acknowledged=1",
            params![
                self.generation,
                self.mid,
                self.session,
                self.submission,
                done
            ],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SESSION: &str = "01111111-2222-7333-8444-555555555555";
    const OTHER: &str = "02222222-2222-7333-8444-555555555555";
    const ID: &str = "03333333-2222-7333-8444-555555555555";
    const STAMP: &str = "2026-03-10T09:10:00Z";

    fn upgrade() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        for sql in [
            "PRAGMA trusted_schema=OFF;",
            include_str!("../pairing.sql"),
            include_str!("../bindings.sql"),
            include_str!("../chat.sql"),
            include_str!("work.sql"),
            "INSERT INTO bindings VALUES('project','claude','main','profile','server','test','alice/test/agent','g','online','key',1,1,NULL,'manual');
             INSERT INTO notices(generation,mid,tid,seq,desktop_pending)
             VALUES ('g','a','work',1,1),('g','b','work',2,1),('g','c','other',3,1);",
            include_str!("handoff.sql"),
            include_str!("handoff.sql"),
            include_str!("receipt.sql"),
            include_str!("receipt.sql"),
        ] {
            c.execute_batch(sql).unwrap();
        }
        c.execute(
            "INSERT INTO work_routes VALUES ('g','codex',?,'req','token','work'),
              ('g','codex',?,'req2','token2','other')",
            [SESSION, OTHER],
        )
        .unwrap();
        c
    }

    fn ack(c: &Connection, mid: &str) {
        acknowledged(
            c,
            "g",
            mid,
            "codex",
            SESSION,
            &json!({"message_id":mid,"read_at":STAMP}),
        )
        .unwrap();
    }

    #[test]
    fn only_a_matching_local_ack_can_suppress_a_work_notice() {
        let c = upgrade();
        let correct = json!({"message_id":"a","read_at":STAMP});
        for bad in [
            json!({"message_id":"b","read_at":STAMP}),
            json!({"message_id":"a","read_at":null}),
            json!({"message_id":"a","read_at":"bad"}),
            json!({"message_id":"a","already_read":true}),
        ] {
            assert!(acknowledged(&c, "g", "a", "codex", SESSION, &bad).is_err());
        }
        for (generation, host, session) in [
            ("g", "codex", OTHER),
            ("g", "claude", SESSION),
            ("old", "codex", SESSION),
        ] {
            acknowledged(&c, generation, "a", host, session, &correct).unwrap();
        }
        assert_eq!(
            pending(&c, "g").unwrap(),
            Some(("a".into(), SESSION.into()))
        );
        ack(&c, "a");
        assert!(!defer_in(&c, "g", "a", SESSION).unwrap());
        assert_eq!(
            pending(&c, "g").unwrap(),
            Some(("b".into(), SESSION.into()))
        );
        assert!(next_cleanup(&c).unwrap().is_none());
        assert_eq!(
            c.query_row("SELECT count(*) FROM notices", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            3
        );
        assert_eq!(
            c.query_row("SELECT count(*) FROM pending_receipts", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }

    #[test]
    fn busy_chat_holds_its_fifo_without_starving_another_chat_or_renewing_the_deadline() {
        let c = upgrade();
        assert!(defer_in(&c, "g", "a", SESSION).unwrap());
        assert_eq!(pending(&c, "g").unwrap(), Some(("c".into(), OTHER.into())));
        c.execute("UPDATE notices SET desktop_pending=0 WHERE mid='c'", [])
            .unwrap();
        c.execute(
            "UPDATE notice_handoffs SET deadline=unixepoch()+20,check_at=0",
            [],
        )
        .unwrap();
        assert_eq!(
            pending(&c, "g").unwrap(),
            Some(("a".into(), SESSION.into()))
        );
        assert!(defer_in(&c, "g", "a", SESSION).unwrap());
        assert!(
            c.query_row(
                "SELECT deadline<=unixepoch()+20 FROM notice_handoffs",
                [],
                |r| r.get::<_, bool>(0)
            )
            .unwrap()
        );
        for shift in [-1, 3600] {
            c.execute(
                "UPDATE notice_handoffs SET deadline=unixepoch()+?,check_at=0",
                [shift],
            )
            .unwrap();
            assert!(!defer_in(&c, "g", "a", SESSION).unwrap());
        }
    }

    #[test]
    fn burst_deadlines_start_at_arrival_and_due_chats_take_turns() {
        let c = upgrade();
        c.execute_batch("DELETE FROM notices;
            INSERT INTO work_routes VALUES('g','codex','third','req3','token3','new');
            INSERT INTO notices(generation,mid,tid,seq,desktop_pending)
            VALUES('g','a','work',1,1),('g','b','work',2,1),('g','c','other',3,1),('g','d','new',4,1);").unwrap();
        assert_eq!(
            c.query_row(
                "SELECT count(*) FROM notice_handoffs WHERE deadline=check_at+60",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            4
        );
        // The two active chats were checked most recently. Although both
        // are due again, an older check on the third thread goes first.
        c.execute(
            "UPDATE notice_handoffs SET check_at=unixepoch()-1 WHERE mid='d'",
            [],
        )
        .unwrap();
        assert_eq!(
            pending(&c, "g").unwrap(),
            Some(("d".into(), "third".into()))
        );
        c.execute(
            "UPDATE notice_handoffs SET deadline=unixepoch()-1,check_at=0",
            [],
        )
        .unwrap();
        ack(&c, "a");
        assert_eq!(
            pending(&c, "g").unwrap(),
            Some(("b".into(), SESSION.into()))
        );
        assert!(!defer_in(&c, "g", "b", SESSION).unwrap());
    }

    #[test]
    fn ack_and_receipt_can_arrive_in_either_order_without_reassigning_the_notice() {
        for ack_first in [true, false] {
            let c = upgrade();
            c.execute("UPDATE notices SET desktop_pending=2 WHERE mid='a'", [])
                .unwrap();
            if ack_first {
                ack(&c, "a");
            }
            assert!(next_cleanup(&c).unwrap().is_none());
            queued_in(&c, "g", "a", OTHER, ID, "wrong chat").unwrap();
            queued_in(&c, "g", "a", SESSION, "invalid", "invalid").unwrap();
            assert!(next_cleanup(&c).unwrap().is_none());
            queued_in(&c, "g", "a", SESSION, ID, "original").unwrap();
            queued_in(&c, "g", "a", SESSION, OTHER, "different").unwrap();
            if !ack_first {
                assert!(next_cleanup(&c).unwrap().is_none());
                ack(&c, "a");
            }
            let item = next_cleanup(&c).unwrap().unwrap();
            assert_eq!(item.session, SESSION);
            assert_eq!(item.submission, ID);
            assert_eq!(item.digest, Sha256::digest(b"original").as_slice());
            item.finish(&c, true).unwrap();
            assert!(next_cleanup(&c).unwrap().is_none());
            assert_eq!(
                c.query_row(
                    "SELECT desktop_pending FROM notices WHERE mid='a'",
                    [],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
                2
            );
        }
    }

    #[test]
    fn cleanup_is_bounded_and_cannot_follow_a_retired_route() {
        for retire in [
            "DELETE FROM notices WHERE mid='a'",
            "DELETE FROM bindings",
            "UPDATE bindings SET generation='other'",
            "DELETE FROM work_routes",
        ] {
            let c = upgrade();
            ack(&c, "a");
            queued_in(&c, "g", "a", SESSION, ID, "original").unwrap();
            assert!(next_cleanup(&c).unwrap().is_some());
            c.execute(retire, []).unwrap();
            assert!(next_cleanup(&c).unwrap().is_none());
        }
        let c = upgrade();
        ack(&c, "a");
        queued_in(&c, "g", "a", SESSION, ID, "original").unwrap();
        for _ in 0..3 {
            next_cleanup(&c)
                .unwrap()
                .unwrap()
                .finish(&c, false)
                .unwrap();
            assert!(next_cleanup(&c).unwrap().is_none());
            c.execute("UPDATE notice_handoffs SET check_at=0", [])
                .unwrap();
        }
        assert!(next_cleanup(&c).unwrap().is_none());
        assert_eq!(
            pending(&c, "g").unwrap(),
            Some(("b".into(), SESSION.into()))
        );
    }

    // A main Codex chat whose CLI queued mail while Desktop held the thread.
    fn main_chat() -> Connection {
        let c = upgrade();
        c.execute(
            "INSERT INTO bindings VALUES('project2','codex',?,'profile2','server','test',
              'alice/test/codex','h','online','key2',1,2,NULL,'manual')",
            [SESSION],
        )
        .unwrap();
        c.execute_batch(
            "INSERT INTO notices(generation,mid,tid,seq,desktop_pending)
             VALUES ('h','m1','main',1,0),('h','m2','main',2,0);",
        )
        .unwrap();
        c
    }

    fn route(c: &Connection) -> String {
        c.query_row(
            "SELECT route FROM chat_state WHERE generation='h'",
            [],
            |r| r.get(0),
        )
        .unwrap()
    }

    fn read(c: &Connection, generation: &str, mid: &str, host: &str, session: &str) {
        acknowledged(
            c,
            generation,
            mid,
            host,
            session,
            &json!({"message_id":mid,"read_at":STAMP}),
        )
        .unwrap();
    }

    fn held(c: &Connection) -> i64 {
        c.query_row("SELECT count(*) FROM queue_receipts", [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn a_read_of_the_queued_mail_restores_the_route_in_either_order() {
        // The CLI result arrives first; only the destination's read of m1 counts.
        let mut c = main_chat();
        receipt_in(&mut c, "h", "m1", SESSION).unwrap();
        assert_eq!(route(&c), "queue_unverified");
        read(&c, "h", "m2", "codex", SESSION);
        read(&c, "h", "m1", "codex", OTHER);
        read(&c, "h", "m1", "claude", SESSION);
        read(&c, "g", "m1", "codex", SESSION);
        assert_eq!(route(&c), "queue_unverified");
        read(&c, "h", "m1", "codex", SESSION);
        assert_eq!(route(&c), "queue_ready");
        assert_eq!(held(&c), 0);
        // The chat reads the mail before the CLI reports the resume warning.
        let mut c = main_chat();
        read(&c, "h", "m1", "codex", SESSION);
        receipt_in(&mut c, "h", "m1", SESSION).unwrap();
        assert_eq!(route(&c), "queue_ready");
        assert_eq!(held(&c), 0);
        // A read of other mail is not a handoff of this one.
        let mut c = main_chat();
        read(&c, "h", "m2", "codex", SESSION);
        receipt_in(&mut c, "h", "m1", SESSION).unwrap();
        assert_eq!(route(&c), "queue_unverified");
    }

    #[test]
    fn a_late_read_cannot_override_a_newer_outcome_or_pairing() {
        // A newer receipt replaces the older one.
        let mut c = main_chat();
        receipt_in(&mut c, "h", "m1", SESSION).unwrap();
        receipt_in(&mut c, "h", "m2", SESSION).unwrap();
        assert_eq!(held(&c), 1);
        read(&c, "h", "m1", "codex", SESSION);
        assert_eq!(route(&c), "queue_unverified");
        read(&c, "h", "m2", "codex", SESSION);
        assert_eq!(route(&c), "queue_ready");
        // A newer route from this or an older client, a removed receipt
        // after a failure, or a changed pairing supersedes the receipt.
        for newer in [
            "UPDATE chat_state SET route='queue_unverified' WHERE generation='h'",
            "UPDATE chat_state SET route='desktop_blocked' WHERE generation='h'",
            "DELETE FROM queue_receipts WHERE generation='h'",
            "UPDATE bindings SET session='03333333-2222-7333-8444-555555555555' WHERE generation='h'",
            "UPDATE bindings SET generation='moved' WHERE generation='h'",
            "DELETE FROM bindings WHERE generation='h'",
        ] {
            let mut c = main_chat();
            receipt_in(&mut c, "h", "m1", SESSION).unwrap();
            c.execute(newer, []).unwrap();
            assert_eq!(held(&c), 0, "{newer}");
            read(&c, "h", "m1", "codex", SESSION);
            let restored: i64 = c
                .query_row(
                    "SELECT count(*) FROM chat_state WHERE route='queue_ready'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(restored, 0, "{newer}");
        }
        // A disabled chat records neither a route nor a receipt.
        let mut c = main_chat();
        c.execute(
            "UPDATE bindings SET state='disabled' WHERE generation='h'",
            [],
        )
        .unwrap();
        assert!(receipt_in(&mut c, "h", "m1", SESSION).is_err());
        assert_eq!(held(&c), 0);
    }
}
