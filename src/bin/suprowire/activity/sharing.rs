//! Default to the existing authorized directory, never expand it. No sessions, errors, project
//! names or timestamps leave the device. Old servers never see a new frame.
use super::{
    Host, Path, Result, SystemTime, Value, ValueEnum, canonical_id, files, json, pairing, receiver,
};
use futures_util::{Stream, stream};
use std::{
    io::{Read, Write},
    time::Duration,
};
use tokio::time::{Instant, sleep};

#[derive(Clone, Copy, ValueEnum)]
pub enum Audience {
    Off,
    /// Other devices with owner access to this address.
    Owner,
    /// Also show this activity to authorized contacts in this space.
    Contacts,
}

fn configure(dir: &Path, generation: &str, choice: Audience) -> Result<&'static str> {
    if !canonical_id(generation) {
        return Err(suprowire::Error::invalid("binding"));
    }
    let path = dir.join(format!("share-activity-{generation}"));
    let value = match choice {
        Audience::Off => "off",
        Audience::Owner => "owner",
        Audience::Contacts => "contacts",
    };
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(value.as_bytes())?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(value)
}

pub fn share(host: Host, choice: Audience) -> Result<Value> {
    let chat = pairing::current(host, None)?;
    let value = configure(&receiver::state_dir(None)?, &chat.generation, choice)?;
    Ok(json!({"agent":chat.agent, "sharing":value}))
}

pub(super) fn audience(dir: &Path, generation: &str) -> Option<&'static str> {
    if !canonical_id(generation) {
        return None;
    }
    let path = dir.join(format!("share-activity-{generation}"));
    // Only a missing preference selects the default. Never treat a broken
    // link, invalid file or read failure as authorization to share.
    match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some("contacts"),
        Ok(_) => {}
        Err(_) => return None,
    }
    let mut value = String::new();
    files::open(&path, false)
        .ok()?
        .take(9)
        .read_to_string(&mut value)
        .ok()?;
    match value.as_str() {
        "owner" => Some("owner"),
        "contacts" => Some("contacts"),
        _ => None,
    }
}

pub fn copy_remote(row: &mut Value, source: &Value) {
    if row["state"] == "online"
        && matches!(
            source["activity"].as_str(),
            Some("working" | "idle" | "problem" | "waiting")
        )
        && matches!(source["activity_ttl"].as_u64(), Some(1..=45))
    {
        row["activity"] = source["activity"].clone();
        row["activity_ttl"] = source["activity_ttl"].clone();
    }
}

type Report = (&'static str, &'static str);
const CLEAR: Report = ("owner", "unknown");

async fn observe(dir: &Path, chat: &pairing::Binding) -> Report {
    let Some(to) = audience(dir, &chat.generation) else {
        return CLEAR;
    };
    let signal = match chat.host {
        Host::Codex => super::codex(std::slice::from_ref(&chat.session))
            .await
            .get(&chat.session)
            .copied(),
        Host::Claude => super::claude(dir, &chat.generation, SystemTime::now()),
    };
    // A move, pause, or audience change during a host query invalidates it.
    if audience(dir, &chat.generation) != Some(to) {
        return CLEAR;
    }
    let route = pairing::db().and_then(|db| {
        db.busy_timeout(Duration::ZERO)?;
        Ok(db.query_row(
            "SELECT route FROM bindings LEFT JOIN chat_state USING(generation)
             WHERE generation=? AND host=? AND session=? AND state='online' AND coalesce(paused_until,0)<=unixepoch()",
            [&chat.generation,chat.host.key(),&chat.session], |r|r.get::<_,Option<String>>(0),
        )?)
    });
    let Ok(route) = route else { return CLEAR };
    let (state, _) = super::classify(route.as_deref(), signal.unwrap_or(super::UNKNOWN));
    if state == "unknown" {
        CLEAR
    } else {
        (to, state)
    }
}

// Poll only on a negotiated, live event connection. With sharing off the
// only work is checking for a preference file. Renew unchanged signals
// every 30s, publish changes on the next tick, and send one clear on opt-out.
pub fn reports(target: &receiver::Target) -> impl Stream<Item = String> + '_ {
    let source = match target {
        receiver::Target::Paired { binding, .. } if canonical_id(&binding.session) => Some(binding),
        _ => None,
    };
    stream::unfold(
        (source, CLEAR, None::<Instant>, true),
        |(source, previous, sent, first)| async move {
            let chat = source?;
            let dir = receiver::state_dir(None).ok()?;
            let mut immediate = first;
            loop {
                if !immediate {
                    sleep(Duration::from_secs(10)).await;
                }
                immediate = false;
                let report = observe(&dir, chat).await;
                if report == previous
                    && (report == CLEAR
                        || sent.is_some_and(|t| t.elapsed() < Duration::from_secs(30)))
                {
                    continue;
                }
                let frame = json!({"type":"activity","audience":report.0,"state":report.1});
                return Some((
                    frame.to_string(),
                    (source, report, Some(Instant::now()), false),
                ));
            }
        },
    )
}

#[test]
fn sharing_is_scoped_to_one_pairing_and_can_be_revoked() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let a = uuid::Uuid::new_v4().to_string();
    let b = uuid::Uuid::new_v4().to_string();
    assert_eq!(audience(dir, &a), Some("contacts"));
    for mode in [Audience::Owner, Audience::Contacts] {
        let value = configure(dir, &a, mode).unwrap();
        assert_eq!(audience(dir, &a), Some(value));
        assert_eq!(audience(dir, &b), Some("contacts"));
    }
    configure(dir, &a, Audience::Off).unwrap();
    assert_eq!(audience(dir, &a), None);
    let saved = dir.join(format!("share-activity-{a}"));
    assert_eq!(std::fs::read_to_string(&saved).unwrap(), "off");
    std::fs::write(&saved, "broken").unwrap();
    assert_eq!(audience(dir, &a), None);
    #[cfg(unix)]
    {
        std::fs::remove_file(&saved).unwrap();
        std::os::unix::fs::symlink(dir.join("missing"), &saved).unwrap();
        assert_eq!(audience(dir, &a), None);
    }
    assert!(configure(dir, "../unsafe", Audience::Owner).is_err());
}

#[test]
fn remote_activity_requires_a_bounded_live_report_and_never_copies_details() {
    for (state, ttl, valid) in [
        ("online", 10, true),
        ("online", 0, false),
        ("online", 46, false),
        ("offline", 20, false),
    ] {
        let mut row = json!({"state":state});
        copy_remote(
            &mut row,
            &json!({"activity":"problem","activity_ttl":ttl,"activity_reason":"private"}),
        );
        assert_eq!(row.get("activity").is_some(), valid);
        assert!(row.get("activity_reason").is_none());
    }
}
