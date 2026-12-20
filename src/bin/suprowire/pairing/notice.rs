//! Paired notices. Only the final local reference is used for routing.
//! A quoted preview is untrusted mail, never part of a send or an acknowledgement.
mod direct;
#[cfg(unix)]
mod publishing;
use super::{Action, Binding, Host, db, handle, stopped, work};
pub(crate) use direct::{Codes, can_restore, direct, publishing};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    fs::{File, TryLockError},
    path::{Path, PathBuf},
    time::Duration,
};
use suprowire::{Address, Error, Result, canonical_id, files};

fn reader_path(dir: &Path, host: Host, session: &str) -> PathBuf {
    dir.join(format!("notices-v1-{}-{session}.lock", host.key()))
}

fn widget_path(dir: &Path, host: Host, session: &str) -> PathBuf {
    dir.join(format!("messages-v1-{}-{session}.lock", host.key()))
}

pub fn show_preview(host: Host, thread: Option<&str>) -> Result<bool> {
    let session = host.session(if host == Host::Codex { thread } else { None })?;
    Ok(!db()?
        .prepare("SELECT 1 FROM hidden_previews WHERE host=? AND session=?")?
        .exists(params![host.key(), session])?)
}

// One Codex process can serve multiple threads. Bound its open descriptors.
pub const MAX_READERS: usize = 128;

// Advertise paired tools only while a compatible server is alive for this chat.
#[derive(Default)]
pub struct Readers(VecDeque<(String, File, Option<File>)>);

impl Readers {
    #[cfg(unix)]
    pub fn snapshot(&self) -> Vec<(String, bool)> {
        self.0
            .iter()
            .map(|(id, _, view)| (id.clone(), view.is_some()))
            .collect()
    }

    #[cfg(unix)]
    pub async fn restore(&mut self, host: Host, mut readers: Vec<(String, bool)>, dir: &Path) {
        // A receiver probing for a live reader can briefly hold the exclusive
        // lock across exec. Retry missing registrations with one bounded wait
        // for the whole set, including any view that failed independently.
        readers.reverse();
        for delay in [0, 2, 8, 32] {
            if delay != 0 {
                tokio::time::sleep(Duration::from_millis(delay)).await;
            }
            readers.retain(|(id, loaded)| {
                !self.register(host, Some(id), *loaded, || Some(dir.into()))
            });
            if readers.is_empty() {
                break;
            }
        }
    }

    pub fn announce(&mut self, host: Host, thread: Option<&str>, loaded_view: bool) {
        if host == Host::Codex
            && let Ok(session) = host.session(thread)
        {
            crate::codex_check::observe_frontend(&session, false);
        }
        self.register(host, thread, loaded_view, || {
            crate::receiver::state_dir(None).ok()
        });
    }

    fn register(
        &mut self,
        host: Host,
        thread: Option<&str>,
        loaded_view: bool,
        directory: impl Fn() -> Option<PathBuf>,
    ) -> bool {
        let Ok(session) = host.session(if host == Host::Codex { thread } else { None }) else {
            return false;
        };
        let shared = |path: PathBuf| {
            let file = files::receiver_file(&path).ok()?;
            file.try_lock_shared().ok()?;
            Some(file)
        };
        if let Some(i) = self.0.iter().position(|(id, ..)| id == &session) {
            self.0.swap(0, i);
        } else {
            let Some(file) = directory().and_then(|d| shared(reader_path(&d, host, &session)))
            else {
                return false;
            };
            if self.0.len() >= MAX_READERS {
                self.0.pop_back();
            }
            self.0.push_front((session, file, None));
        }
        // A later tool request can omit UI capabilities even while the
        // same chat still has the resource loaded.
        let (id, _, view) = &mut self.0[0];
        if loaded_view && view.is_none() {
            *view = directory().and_then(|d| shared(widget_path(&d, host, id)));
        }
        !loaded_view || view.is_some()
    }
}

// Two concurrent probes must never mistake each other for a live reader.
fn compact(dir: &Path, host: Host, session: &str) -> bool {
    if !canonical_id(session) {
        return false;
    }
    held(&reader_path(dir, host, session)) == Some(true)
}

// An inconclusive probe must suppress the preview for either lock.
fn held(path: &Path) -> Option<bool> {
    if !path.try_exists().ok()? {
        return Some(false);
    }
    let probe = files::receiver_file(&path.with_extension("probe")).ok()?;
    probe.try_lock().ok()?;
    match files::receiver_file(path).ok()?.try_lock() {
        Ok(()) => Some(false),
        Err(TryLockError::WouldBlock) => Some(true),
        Err(TryLockError::Error(_)) => None,
    }
}

pub fn preferences(host: Host, enabled: Option<bool>) -> Result<Value> {
    let session = host.session(None)?;
    let mut conn = db()?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Allow hiding previews before pairing or sending a first message.
    if let Some(enabled) = enabled {
        tx.execute(
            if enabled {
                "DELETE FROM hidden_previews WHERE host=? AND session=?"
            } else {
                "INSERT OR IGNORE INTO hidden_previews(host,session) VALUES(?,?)"
            },
            params![host.key(), session],
        )?;
    }
    let (previews, routed): (bool, bool) = tx.query_row(
        "SELECT NOT EXISTS(SELECT 1 FROM hidden_previews WHERE host=?1 AND session=?2),
            EXISTS(SELECT 1 FROM bindings WHERE host=?1 AND session=?2 AND generation IN active_receivers
            UNION ALL SELECT 1 FROM work_routes WHERE host=?1 AND session=?2 AND generation IN active_receivers)",
        params![host.key(), session], |r| Ok((r.get(0)?, r.get(1)?))
    )?;
    let supported = compact(&crate::receiver::state_dir(None)?, host, &session);
    tx.commit()?;
    Ok(json!({"previews":previews, "has_route":routed, "compact_notices":supported}))
}

// Codes have at most nine digits. A full message ID still works beyond that.
const MAX_CODE: i64 = 999_999_999;

// The write transaction serializes allocation, including retries of a pending handoff.
fn reference(conn: &Connection, generation: &str, mid: &str) -> Result<String> {
    if !canonical_id(mid) {
        return Err(Error::invalid("message ID"));
    }
    let find = || {
        conn.query_row(
            "SELECT tag FROM notice_refs WHERE generation=? AND mid=?",
            params![generation, mid],
            |r| r.get::<_, i64>(0),
        )
        .optional()
    };
    let tag = match find()? {
        Some(tag) => tag,
        None => {
            // A converted 2.4 database keeps its six-digit codes, and some
            // are all digits. New codes skip that range, so that a code
            // never names two messages.
            conn.execute(
                "UPDATE sqlite_sequence SET seq=999999
                 WHERE name='notice_refs' AND seq BETWEEN 99999 AND 999998
                 AND EXISTS (SELECT 1 FROM sqlite_schema WHERE name='legacy_notice_refs')",
                [],
            )?;
            conn.execute(
                "INSERT INTO notice_refs(generation,mid) VALUES(?,?)",
                params![generation, mid],
            )?;
            conn.last_insert_rowid()
        }
    };
    Ok(if tag <= MAX_CODE {
        format!("#{tag}")
    } else {
        mid.to_owned()
    })
}

/// The short code that a headless chat receives for this notice.
pub fn code(generation: &str, mid: &str) -> Result<String> {
    let mut conn = db()?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let code = reference(&tx, generation, mid)?;
    tx.commit()?;
    Ok(code)
}

// "#42": decimal, no leading zero. Codes of older clients had six hex digits.
fn tag(id: &str) -> Option<i64> {
    let digits = id.strip_prefix('#')?;
    (!digits.is_empty()
        && digits.len() <= 9
        && !digits.starts_with('0')
        && digits.bytes().all(|c| c.is_ascii_digit()))
    .then(|| digits.parse().ok())
    .flatten()
}

pub(super) fn lookup(
    conn: &Connection,
    host: Host,
    session: &str,
    id: &str,
) -> Result<Option<(String, String)>> {
    // Exact match only. Never search UUID prefixes or resolve a code across chats.
    let row = |r: &rusqlite::Row| Ok((r.get(0)?, r.get(1)?));
    if canonical_id(id) {
        return Ok(conn
            .query_row(
                "SELECT generation,mid FROM notice_targets WHERE host=? AND session=? AND mid=?",
                params![host.key(), session, id],
                row,
            )
            .optional()?);
    }
    let (tag, old) = (tag(id), legacy(id));
    if tag.is_none() && old.is_none() {
        return Err(Error::invalid("message ID"));
    }
    if let Some(tag) = tag
        && let Some(found) = conn
            .query_row(
                "SELECT generation,mid FROM notice_refs JOIN notice_targets USING(generation,mid)
              WHERE host=? AND session=? AND tag=?",
                params![host.key(), session, tag],
                row,
            )
            .optional()?
    {
        return Ok(Some(found));
    }
    let Some(old) = old else { return Ok(None) };
    if !conn
        .prepare_cached("SELECT 1 FROM sqlite_schema WHERE name='legacy_notice_refs'")?
        .exists([])?
    {
        return Ok(None);
    }
    Ok(conn
        .query_row(
            "SELECT generation,mid FROM legacy_notice_refs JOIN notice_targets USING(generation,mid)
          WHERE host=? AND session=? AND tag=?",
            params![host.key(), session, old],
            row,
        )
        .optional()?)
}

// A six-digit hex code of a notice that a chat accepted before the update
// to 3.0. The conversion keeps these until their notice is gone. A code
// such as #123456 also reads as a decimal code, which the converted
// database never issues.
fn legacy(id: &str) -> Option<&str> {
    let digits = id.strip_prefix('#')?;
    (digits.len() == 6
        && digits
            .bytes()
            .all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')))
    .then_some(digits)
}

/// Keep the codes of 2.4 notices that a chat may still hold.
pub(crate) const LEGACY_CODES: &str = "
    CREATE TABLE legacy_notice_refs (
        tag TEXT PRIMARY KEY NOT NULL, generation TEXT NOT NULL, mid TEXT NOT NULL
    ) WITHOUT ROWID;
    INSERT INTO legacy_notice_refs SELECT tag,generation,mid FROM notice_refs
        WHERE generation IS NOT NULL AND mid IS NOT NULL
        AND length(tag)=6 AND tag NOT GLOB '*[^0-9a-f]*';
    CREATE INDEX legacy_notice_target ON legacy_notice_refs(generation,mid);
    CREATE TRIGGER retire_legacy_notice_ref AFTER DELETE ON notices BEGIN
        DELETE FROM legacy_notice_refs WHERE generation=old.generation AND mid=old.mid;
    END;";

// Strip hidden payloads, bidi overrides and blank fillers. Keep individual
// joiners in common emoji and writing systems that use them for shaping.
fn hidden(c: char, before: &str, after: &str) -> bool {
    let prev = || before.chars().next_back().unwrap_or(' ');
    let next = || after.chars().next().unwrap_or(' ');
    let emoji = |ch| matches!(ch, '\u{2600}'..='\u{27bf}' | '\u{1f000}'..='\u{1faff}');
    let shaping = |ch| matches!(ch, '\u{0600}'..='\u{0dff}');
    match c {
        '\u{fe0f}' => !emoji(prev()),
        '\u{200d}' if (emoji(prev()) || prev() == '\u{fe0f}') && emoji(next()) => false,
        '\u{200c}' | '\u{200d}' => !(shaping(prev()) && shaping(next())),
        _ => {
            c.is_control()
                || matches!(c,
                    '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}'..='\u{1160}' | '\u{17b4}'..='\u{17b5}'
                    | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
                    | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0e}'
                    | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{13430}'..='\u{13440}'
                    | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}'
                )
        }
    }
}

fn excerpt(body: &str, limit: usize) -> String {
    let mut text = String::new();
    let mut space = false;
    let mut remaining = limit;
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        if c.is_whitespace() {
            space = !text.is_empty();
            continue;
        }
        if hidden(c, if space { "" } else { &text }, chars.as_str()) {
            continue;
        }
        if remaining <= usize::from(space) {
            // Prefer a complete final word, but keep long unbroken text useful.
            if !space
                && let Some((head, tail)) = text.rsplit_once(' ')
                && tail.chars().count() < 20
            {
                text.truncate(head.len());
            }
            text.push('…');
            break;
        }
        if space {
            text.push(' ');
            space = false;
            remaining -= 1;
        }
        // Keep the quote boundary and the final routing token unambiguous.
        text.push(match c {
            '“'..='‟' | '＂' | '〝'..='〟' | '❝' | '❞' | '«' | '»' => '"',
            '#' | '＃' | '﹟' | '♯' => '№',
            '✉' => '✧',
            '`' => '′',
            '<' => '‹',
            '>' => '›',
            _ => c,
        });
        remaining -= 1;
    }
    text
}

fn format_notice(item: Option<&Value>, enabled: bool, multiline: bool, code: &str) -> String {
    let Some((item, sender)) = item.and_then(|m| Some((m, Address::parse(m["sender"].as_str()?)?)))
    else {
        return format!("SuproWire  {code}");
    };
    let mut output = format!("{sender} · SuproWire");
    if enabled {
        let count = item["attachments"].as_array().map_or(0, Vec::len);
        if count > 0 {
            output.push_str(&format!("  📎 {count}"));
        }
        if let Some(body) = item["body"].as_str() {
            let brief = count > 0
                || body.lines().nth(2).is_some()
                || item["subject"]
                    .as_str()
                    .is_some_and(|s| s.to_ascii_lowercase().contains("review"));
            let text = excerpt(body, if brief { 80 } else { 140 });
            if !text.is_empty() {
                output.push_str(if multiline { "\n" } else { "  " });
                output.push_str(&format!("„{text}“"));
            }
        }
    }
    format!("{output}  {code}")
}

struct Delivery<'a> {
    generation: &'a str,
    mid: &'a str,
    host: Host,
    session: &'a str,
}

impl Delivery<'_> {
    // Recheck the exact destination and its current preference after any network
    // request. A pause, move, or concurrent acknowledgement cancels this attempt.
    fn render(
        &self,
        conn: &mut Connection,
        dir: &Path,
        item: Option<&Value>,
        multiline: bool,
        queued: bool,
    ) -> Result<Option<String>> {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some(enabled) = tx
            .query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM hidden_previews WHERE host=?1 AND session=?2)
             FROM notice_targets WHERE host=?1 AND session=?2 AND generation=?3 AND mid=?4
             AND coalesce(paused_until,0)<=unixepoch() AND (NOT ?5 OR EXISTS(
                 SELECT 1 FROM waiting_notices WHERE host=?1 AND session=?2 AND generation=?3 AND mid=?4))",
                params![
                    self.host.key(),
                    self.session,
                    self.generation,
                    self.mid,
                    queued
                ],
                |r| r.get::<_, bool>(0),
            )
            .optional()?
        else {
            return Ok(None);
        };
        let code = reference(&tx, self.generation, self.mid)?;
        let notice = self.format(dir, item, enabled, multiline, &code);
        tx.commit()?;
        Ok(Some(notice))
    }
    fn format(
        &self,
        dir: &Path,
        item: Option<&Value>,
        enabled: bool,
        multiline: bool,
        code: &str,
    ) -> String {
        // Without a live chat server, a bare wake-up carries only the code.
        if compact(dir, self.host, self.session) {
            // Keep the wakeup and its routing code, but let the verified incoming
            // tool result show the body once the chat has fetched the resource.
            let enabled =
                enabled && held(&widget_path(dir, self.host, self.session)) == Some(false);
            format_notice(item, enabled, multiline, code)
        } else {
            format!("SuproWire ✉ {code}")
        }
    }
}

// Work and Desktop queues can survive restarts. Fetch the original without
// marking it read. On a network failure still deliver a usable reference.
pub async fn pending(
    generation: &str,
    mid: &str,
    host: Host,
    session: &str,
    multiline: bool,
) -> Result<Option<String>> {
    let dir = crate::receiver::state_dir(None)?;
    let delivery = Delivery {
        generation,
        mid,
        host,
        session,
    };
    if !canonical_id(session) || !reader_path(&dir, host, session).exists() {
        return delivery.render(&mut db()?, &dir, None, multiline, true);
    }
    let binding = match work::by_generation(&db()?, generation) {
        Ok(binding) => binding,
        Err(e) if e.code == "wrong_chat" => return Ok(None),
        Err(e) => return Err(e),
    };
    let result = tokio::time::timeout(Duration::from_secs(2), handle(&binding, mid, Action::Read))
        .await
        .ok()
        .and_then(Result::ok);
    delivery.render(
        &mut db()?,
        &dir,
        result.as_ref().and_then(|v| v.get("message")),
        multiline,
        true,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    const MID: &str = "abcdef00-1234-4567-89ab-000000000001";
    const SECOND: &str = "abcdef00-1234-4567-89ab-000000000002";
    const THIRD: &str = "abcdef00-1234-4567-89ab-000000000003";

    fn upgraded() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        for sql in [
            include_str!("../pairing.sql"),
            include_str!("../bindings.sql"),
            include_str!("../chat.sql"),
            include_str!("work.sql"),
        ] {
            conn.execute_batch(sql).unwrap();
        }
        conn.execute_batch(
            "INSERT INTO bindings(project,host,session,profile,origin,namespace,agent,generation,state,credential)
             VALUES('project','claude','chat','profile','server','default','alice/test','g','online','key');"
        ).unwrap();
        for mid in [MID, SECOND] {
            conn.execute(
                "INSERT INTO notices(generation,mid,tid,seq,desktop_pending) VALUES('g',?,'t',1,1)",
                [mid],
            )
            .unwrap();
        }
        conn.execute_batch(include_str!("notice.sql")).unwrap();
        conn.execute_batch(include_str!("handoff.sql")).unwrap();
        conn
    }

    #[test]
    fn short_codes_are_exact_stable_and_never_recycled() {
        let conn = upgraded();
        let find = |id| {
            lookup(&conn, Host::Claude, "chat", id)
                .unwrap()
                .map(|(_, mid)| mid)
        };
        assert_eq!(find(MID).as_deref(), Some(MID));
        assert!(find("#1").is_none());
        let first = reference(&conn, "g", MID).unwrap();
        let second = reference(&conn, "g", SECOND).unwrap();
        assert_eq!((first.as_str(), second.as_str()), ("#1", "#2"));
        assert_eq!(second, reference(&conn, "g", SECOND).unwrap());
        assert_eq!(find(&second).as_deref(), Some(SECOND));
        assert!(lookup(&conn, Host::Claude, "chat", &first[1..]).is_err());
        assert!(
            lookup(&conn, Host::Codex, "chat", &first)
                .unwrap()
                .is_none()
        );
        assert!(
            lookup(&conn, Host::Claude, "other", &first)
                .unwrap()
                .is_none()
        );
        // Six-digit hex codes resolve only through a converted 2.4 mapping.
        for old in ["#000001", "#abcdef", "#123456"] {
            assert!(find(old).is_none(), "{old}");
        }
        for invalid in [
            "#01",
            "#0",
            "##1",
            " #1",
            "#1\n",
            "#1a",
            "#ABCDEF",
            "#abcdef0",
            "#1234567890",
            "1",
            "#１",
            "",
        ] {
            assert!(
                lookup(&conn, Host::Claude, "chat", invalid).is_err(),
                "{invalid:?}"
            );
        }
        conn.execute("DELETE FROM notices WHERE mid=?", [MID])
            .unwrap();
        assert_eq!(
            conn.query_row("SELECT count(*) FROM notice_refs", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
        conn.execute(
            "INSERT INTO notices(generation,mid,tid,seq) VALUES('g',?,'t',2)",
            [MID],
        )
        .unwrap();
        // A retired code is never issued again, even after the newest is gone.
        conn.execute("DELETE FROM notices WHERE mid=?", [SECOND])
            .unwrap();
        assert_eq!(reference(&conn, "g", MID).unwrap(), "#3");
        assert!(find(&first).is_none());
    }

    #[test]
    fn converted_2_4_codes_resolve_until_their_notice_is_gone() {
        let conn = upgraded();
        conn.execute_batch(&format!(
            "ALTER TABLE notice_refs RENAME TO new_refs;
             CREATE TABLE notice_refs (tag TEXT PRIMARY KEY NOT NULL, generation TEXT, mid TEXT);
             INSERT INTO notice_refs VALUES('00010e','g','{MID}'),('123456','g','{MID}'),
                 ('ffffff',NULL,NULL),('zzzzzz','g','{MID}');
             {LEGACY_CODES}
             DROP TABLE notice_refs; ALTER TABLE new_refs RENAME TO notice_refs;"
        ))
        .unwrap();
        let find = |id| {
            lookup(&conn, Host::Claude, "chat", id)
                .unwrap()
                .map(|(_, mid)| mid)
        };
        assert_eq!(find("#00010e").as_deref(), Some(MID));
        assert!(find("#ffffff").is_none());
        // An old code made only of digits also reads as a decimal code. New
        // codes skip the six-digit range, so it keeps naming its own mail.
        assert_eq!(find("#123456").as_deref(), Some(MID));
        conn.execute(
            "INSERT OR REPLACE INTO sqlite_sequence(name,seq) VALUES('notice_refs',99998)",
            [],
        )
        .unwrap();
        assert_eq!(reference(&conn, "g", SECOND).unwrap(), "#99999");
        assert_eq!(reference(&conn, "g", THIRD).unwrap(), "#1000000");
        assert_eq!(find("#123456").as_deref(), Some(MID));
        assert!(
            lookup(&conn, Host::Claude, "other", "#00010e")
                .unwrap()
                .is_none()
        );
        assert_eq!(
            conn.query_row(
                "SELECT group_concat(tag) FROM legacy_notice_refs",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
            "00010e,123456"
        );
        conn.execute("DELETE FROM notices WHERE mid=?", [MID])
            .unwrap();
        assert!(find("#00010e").is_none());
        // Once its mail is gone, the old code names no other message.
        assert!(find("#123456").is_none());
        assert!(
            !conn
                .prepare("SELECT 1 FROM legacy_notice_refs")
                .unwrap()
                .exists([])
                .unwrap()
        );
    }

    #[test]
    fn codes_past_nine_digits_fall_back_to_the_message_id() {
        let conn = upgraded();
        conn.execute(
            "UPDATE sqlite_sequence SET seq=? WHERE name='notice_refs'",
            [MAX_CODE - 1],
        )
        .unwrap();
        conn.execute(
            "INSERT OR IGNORE INTO sqlite_sequence(name,seq) VALUES('notice_refs',?)",
            [MAX_CODE - 1],
        )
        .unwrap();
        assert_eq!(reference(&conn, "g", MID).unwrap(), "#999999999");
        assert_eq!(reference(&conn, "g", SECOND).unwrap(), SECOND);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn restore_retries_a_probe_on_either_registration() {
        let dir = tempfile::tempdir().unwrap();
        let host = Host::Codex;
        let expected = vec![(MID.to_string(), true), (SECOND.to_string(), true)];
        let reader = files::receiver_file(&reader_path(dir.path(), host, MID)).unwrap();
        let widget = files::receiver_file(&widget_path(dir.path(), host, SECOND)).unwrap();
        reader.try_lock().unwrap();
        widget.try_lock().unwrap();
        let mut readers = Readers::default();
        {
            let restore = readers.restore(host, expected.clone(), dir.path());
            tokio::pin!(restore);
            assert!(futures_util::poll!(&mut restore).is_pending());
            drop((reader, widget));
            restore.await;
        }
        assert_eq!(readers.snapshot(), expected);
    }

    #[test]
    fn pending_preview_rechecks_current_destination_and_preference() {
        let mut conn = upgraded();
        let dir = tempfile::tempdir().unwrap();
        let session = Uuid::new_v4().to_string();
        conn.execute("UPDATE bindings SET session=?", [&session])
            .unwrap();
        let delivery = Delivery {
            generation: "g",
            mid: MID,
            host: Host::Claude,
            session: &session,
        };
        let item =
            json!({"sender":"alice/sw/review","body":"A sensitive message","attachments":[{}]});
        let render = |conn: &mut Connection| {
            delivery
                .render(conn, dir.path(), Some(&item), false, true)
                .unwrap()
        };
        let bare = "SuproWire ✉ #1";
        assert_eq!(render(&mut conn).unwrap(), bare);
        let reader =
            files::receiver_file(&reader_path(dir.path(), Host::Claude, &session)).unwrap();
        reader.try_lock_shared().unwrap();
        conn.execute("INSERT INTO chat_state VALUES('g',unixepoch()+60,NULL)", [])
            .unwrap();
        assert!(render(&mut conn).is_none());
        conn.execute("DELETE FROM chat_state", []).unwrap();
        conn.execute("INSERT INTO hidden_previews VALUES('claude',?)", [&session])
            .unwrap();
        assert_eq!(
            render(&mut conn).unwrap(),
            "alice/sw/review · SuproWire  #1"
        );
        conn.execute("DELETE FROM hidden_previews", []).unwrap();
        assert_eq!(
            render(&mut conn).unwrap(),
            "alice/sw/review · SuproWire  📎 1  „A sensitive message“  #1"
        );
        let widget = widget_path(dir.path(), Host::Claude, &session);
        let widget_lock = files::receiver_file(&widget).unwrap();
        widget_lock.try_lock_shared().unwrap();
        let other_probe = files::receiver_file(&widget.with_extension("probe")).unwrap();
        other_probe.try_lock().unwrap();
        assert_eq!(
            render(&mut conn).unwrap(),
            "alice/sw/review · SuproWire  #1"
        );
        drop(reader);
        assert_eq!(render(&mut conn).unwrap(), bare);
        conn.execute("UPDATE notices SET desktop_pending=0", [])
            .unwrap();
        assert!(render(&mut conn).is_none());
        conn.execute_batch("UPDATE notices SET desktop_pending=1; DELETE FROM bindings;")
            .unwrap();
        assert!(render(&mut conn).is_none());
    }

    #[test]
    fn excerpt_filters_hidden_payloads_and_lookalikes_but_keeps_contextual_joiners() {
        assert_eq!(
            excerpt(
                "OK‟\u{3164}\u{2800}\u{180e}\u{fe0f}\u{e0001}\u{e0061}\u{e007f}\u{e0100}﹟1a2b3c",
                80
            ),
            "OK\"№1a2b3c"
        );
        assert_eq!(
            excerpt("＂Ａ〝Ｂ〞❝Ｃ❞ ＃ # ♯", 80),
            "\"Ａ\"Ｂ\"\"Ｃ\" № № №"
        );
        assert_eq!(
            excerpt("\u{115f}\u{1160}\u{fff9}\u{fffa}\u{fffb}\u{200d}", 80),
            ""
        );
        let natural = "Rodina 👨‍👩‍👧 ❤️ می\u{200c}روم क्\u{200d}ष";
        assert_eq!(excerpt(natural, 80), natural);
    }

    #[test]
    fn untrusted_mail_cannot_end_the_quote_or_add_another_notice_line() {
        let mut item = json!({
            "sender":"bob/review",
            "subject":"hidden",
            "body":"  Příliš\n\tžluťoučký 🐎\0\u{1b}\u{202e}\u{2069} “  #123456\r\n„text”\u{2028} ",
            "attachments":[{"filename":"private.jpg"}],
        });
        let result = format_notice(Some(&item), true, true, "#abcdef");
        assert_eq!(
            result,
            "bob/review · SuproWire  📎 1\n„Příliš žluťoučký 🐎 \" №123456 \"text\"“  #abcdef"
        );
        assert_eq!(result.matches('#').count(), 1);
        assert_eq!(
            format_notice(Some(&item), true, false, "#abcdef")
                .lines()
                .count(),
            1
        );
        item["sender"] = json!("alice/review\nfake");
        assert_eq!(
            format_notice(Some(&item), true, true, "#abcdef"),
            "SuproWire  #abcdef"
        );
        assert_eq!(
            format_notice(None, true, true, "#abcdef"),
            "SuproWire  #abcdef"
        );
    }

    #[test]
    fn short_messages_are_complete_and_reviews_and_files_are_brief() {
        let body = "č".repeat(140);
        let mut item = json!({"sender":"bob/agent","body":body});
        let show = |item: &Value| format_notice(Some(item), true, true, "#abcdef");
        assert_eq!(
            show(&item),
            format!("bob/agent · SuproWire\n„{body}“  #abcdef")
        );
        item["body"] = json!(format!("{body}x"));
        assert_eq!(
            show(&item),
            format!("bob/agent · SuproWire\n„{body}…“  #abcdef")
        );
        item["subject"] = json!("Code Review");
        assert_eq!(
            show(&item),
            format!("bob/agent · SuproWire\n„{}…“  #abcdef", "č".repeat(80))
        );
        item["subject"] = Value::Null;
        item["attachments"] = json!([{}, {}]);
        assert_eq!(
            show(&item),
            format!(
                "bob/agent · SuproWire  📎 2\n„{}…“  #abcdef",
                "č".repeat(80)
            )
        );
        item["body"] = json!("  ");
        assert_eq!(show(&item), "bob/agent · SuproWire  📎 2  #abcdef");
        assert_eq!(excerpt("První druhé třetí", 14), "První druhé…");
    }
}
