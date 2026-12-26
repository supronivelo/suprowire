//! Optional local observations, independent of delivery and contact permissions.
//! Only the current coarse state is shared, with your own computers by default.
mod sharing;
pub(crate) use sharing::Preference;
pub use sharing::{Audience, copy_remote, reports, share};
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod desktop;

use crate::{Host, pairing, receiver};
use clap::ValueEnum;
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    path::Path,
    time::{Duration, SystemTime},
};
use suprowire::{Error, Result, canonical_id, files};

type Signal = (&'static str, &'static str);
const UNKNOWN: Signal = ("unknown", "unknown");
const TTL: Duration = Duration::from_secs(90);

#[derive(Clone, Copy, ValueEnum)]
pub enum DesktopState {
    Working,
    Waiting,
    Idle,
    Unknown,
}

// Use a generation, not an address that can be moved to another chat. An
// observation replaces a single tiny private file; no history is retained.
fn record(dir: &Path, generation: &str, state: DesktopState) -> Result<()> {
    if !canonical_id(generation) {
        return Err(Error::invalid("binding"));
    }
    let file = dir.join(format!("activity-{generation}"));
    let value = match state {
        DesktopState::Working => "working",
        DesktopState::Waiting => "waiting",
        DesktopState::Idle => "idle",
        DesktopState::Unknown => {
            match std::fs::remove_file(file) {
                Ok(()) => (),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(e) => return Err(e.into()),
            }
            return Ok(());
        }
    };
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(value.as_bytes())?;
    tmp.persist(file).map_err(|e| e.error)?;
    Ok(())
}

pub fn report(state: DesktopState) -> Result<Value> {
    let chat = pairing::current(Host::Claude, None)?;
    let dir = receiver::live::dir(&receiver::state_dir(None)?);
    record(&dir, &chat.generation, state)?;
    Ok(Value::Null)
}

fn claude(dir: &Path, generation: &str, now: SystemTime) -> Option<Signal> {
    if !canonical_id(generation) {
        return None;
    }
    let file = files::open(&dir.join(format!("activity-{generation}")), false).ok()?;
    let age = now
        .duration_since(file.metadata().ok()?.modified().ok()?)
        .ok()?;
    if age >= TTL {
        return None;
    }
    let mut state = String::new();
    file.take(8).read_to_string(&mut state).ok()?;
    match state.as_str() {
        "working" => Some(("working", "unknown")),
        "waiting" => Some(("waiting", "input")),
        "idle" => Some(("idle", "unknown")),
        _ => None,
    }
}

// Retire observations after a pairing change commits. Keep address-level
// preferences across disconnects. A cleanup failure must not roll back a move.
pub(crate) fn prune(conn: &rusqlite::Connection) {
    let Ok(dir) = receiver::state_dir(None) else {
        return;
    };
    let live = receiver::live::dir(&dir);
    prune_in(conn, &dir);
    if live != dir {
        prune_in(conn, &live);
    }
}

fn prune_in(conn: &rusqlite::Connection, dir: &Path) {
    let Ok(entries) = dir.read_dir() else { return };
    let Ok(mut active) = conn.prepare("SELECT 1 FROM bindings WHERE generation=?") else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(id) = name
            .strip_prefix("activity-")
            .or_else(|| name.strip_prefix("receiver-"))
        else {
            continue;
        };
        if canonical_id(id)
            && matches!(active.exists([id]), Ok(false))
            && entry.file_type().is_ok_and(|t| t.is_file())
        {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

struct Chat {
    state: String,
    generation: String,
    agent: String,
    host: String,
    session: String,
    route: Option<String>,
    preference: Preference,
}

fn connected(dir: &Path) -> Result<Vec<Chat>> {
    let db = pairing::db()?;
    let mut stmt = db.prepare(
        "SELECT generation,agent,host,session,route,origin,namespace_id,agent_id,state FROM bindings LEFT JOIN chat_state USING(generation)
         WHERE state NOT IN ('disabled','off') AND session IS NOT NULL AND generation NOT IN work_senders
         AND coalesce(paused_until,0)<=unixepoch() ORDER BY agent LIMIT 512",
    )?;
    let rows = stmt
        .query_map([], |row| {
            Ok(Chat {
                state: row.get(8)?,
                generation: row.get(0)?,
                agent: row.get(1)?,
                host: row.get(2)?,
                session: row.get(3)?,
                route: row.get(4)?,
                preference: Preference::new(&row.get::<_, String>(5)?, row.get(6)?, row.get(7)?),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let live = receiver::live::dir(dir);
    let mut chats = Vec::new();
    for chat in rows {
        if canonical_id(&chat.generation)
            && receiver::live::state(&live, &chat.generation, chat.state.clone()) == "online"
            && pairing::listening(dir, &chat.host, &chat.session)?
        {
            chats.push(chat);
        }
    }
    Ok(chats)
}

fn classify(route: Option<&str>, observed: Signal) -> Signal {
    // A real delivery failure outranks an idle model. A failed metadata
    // request or an unsupported monitor is not itself a delivery failure.
    match route {
        Some("desktop_blocked" | "queue_unavailable") => ("problem", "host_unavailable"),
        Some("thread_unverified") if matches!(observed.0, "unknown" | "sleeping") => {
            ("problem", "thread_unavailable")
        }
        _ => observed,
    }
}

async fn codex(sessions: &[String]) -> std::collections::HashMap<String, Signal> {
    let signals = crate::codex_check::probe_activity(sessions).await;
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    let signals = {
        let mut signals = signals;
        desktop::supplement(&mut signals);
        signals
    };
    signals
}

pub(crate) fn codex_writer_free(home: &Path, session: &str) -> bool {
    codex_writer_held(home, session) == Some(false)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn codex_writer_held(home: &Path, session: &str) -> Option<bool> {
    desktop::writer_held(home, session)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn codex_writer_busy(session: &str) -> Option<bool> {
    let mut signals =
        std::collections::HashMap::from([(session.to_owned(), ("unknown", "not_loaded"))]);
    desktop::supplement(&mut signals);
    match signals.get(session)?.0 {
        "working" | "waiting" => Some(true),
        "idle" | "sleeping" => Some(false),
        _ => None,
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(crate) fn codex_writer_busy(_: &str) -> Option<bool> {
    None
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(crate) fn codex_writer_held(home: &Path, session: &str) -> Option<bool> {
    // Codex removes writer files on normal shutdown. Without a read-only
    // lock query, an existing file is possible ownership, even after a crash.
    (canonical_id(session)
        && home
            .join("thread-writer-locks")
            .join(format!("{session}.lock"))
            .symlink_metadata()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound))
    .then_some(false)
}

pub async fn list() -> Result<Value> {
    let dir = receiver::state_dir(None)?;
    let chats = connected(&dir)?;
    let sessions: Vec<_> = chats
        .iter()
        .filter(|chat| chat.host == "codex")
        .map(|chat| chat.session.clone())
        .collect();
    let signals = codex(&sessions).await;
    let live = receiver::live::dir(&dir);
    let mut bindings = Vec::new();
    for chat in chats {
        let observed = match chat.host.as_str() {
            "codex" => signals.get(&chat.session).copied(),
            "claude" => claude(&live, &chat.generation, SystemTime::now()),
            _ => None,
        };
        let (activity, reason) = classify(chat.route.as_deref(), observed.unwrap_or(UNKNOWN));
        bindings.push(
            json!({"agent":chat.agent, "generation":chat.generation, "client":chat.host,
            "activity":activity, "activity_reason":reason, "sharing":chat.preference.audience(&dir).unwrap_or("off")}),
        );
    }
    Ok(json!({"bindings":bindings}))
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &str = "11111111-2222-4333-a444-555555555555";

    #[test]
    fn observations_expire_and_do_not_follow_a_replacement_chat() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        for (state, expected) in [
            (DesktopState::Idle, ("idle", "unknown")),
            (DesktopState::Working, ("working", "unknown")),
            (DesktopState::Waiting, ("waiting", "input")),
        ] {
            record(dir, ID, state).unwrap();
            let now = SystemTime::now();
            assert_eq!(claude(dir, ID, now), Some(expected));
            assert_eq!(claude(dir, ID, now + TTL), None);
            assert_eq!(claude(dir, ID, now - TTL), None);
            assert_eq!(claude(dir, &uuid::Uuid::new_v4().to_string(), now), None);
        }
        record(dir, ID, DesktopState::Unknown).unwrap();
        assert_eq!(claude(dir, ID, SystemTime::now()), None);
        assert!(record(dir, "../x", DesktopState::Idle).is_err());
    }

    #[test]
    fn only_a_confirmed_unloaded_thread_can_sleep() {
        let sleeping = ("sleeping", "not_loaded");
        for route in [None, Some("queue_ready"), Some("desktop_ready")] {
            assert_eq!(classify(route, sleeping), sleeping);
            for other in [
                UNKNOWN,
                ("unknown", "host_unavailable"),
                ("idle", "unknown"),
            ] {
                assert_eq!(classify(route, other), other);
            }
        }
        for route in ["queue_unavailable", "desktop_blocked", "thread_unverified"] {
            assert_eq!(classify(Some(route), sleeping).0, "problem");
        }
    }

    #[test]
    fn an_unprobed_not_loaded_reply_is_not_evidence_of_sleep() {
        let raw = ("unknown", "not_loaded");
        for route in [None, Some("queue_ready"), Some("desktop_ready")] {
            assert_eq!(classify(route, raw), raw);
        }
        assert_eq!(classify(Some("thread_unverified"), raw).0, "problem");
    }

    #[test]
    fn no_idle_inference_and_explicit_failures_take_priority() {
        for route in [
            "queue_ready",
            "desktop_ready",
            "monitor_unverified",
            "desktop_waiting",
        ] {
            assert_eq!(classify(Some(route), UNKNOWN), UNKNOWN);
        }
        assert_eq!(
            classify(Some("desktop_blocked"), ("idle", "unknown")),
            ("problem", "host_unavailable")
        );
        assert_eq!(
            classify(Some("queue_ready"), ("problem", "model_error")),
            ("problem", "model_error")
        );
    }
}
