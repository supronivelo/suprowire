//! Default to the existing authorized directory, never expand it. No sessions, errors, project
//! names or timestamps leave the device. Old servers never see a new frame.
use super::{
    Host, Path, Result, SystemTime, Value, ValueEnum, canonical_id, files, json, pairing, receiver,
};
use futures_util::{StreamExt, stream};
use std::{
    io::{Read, Write},
    time::Duration,
};
use tokio::time::{Instant, sleep};

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Audience {
    Off,
    /// Other devices with owner access to this address.
    Owner,
    /// Also show this activity to authorized contacts in this space.
    Contacts,
}

impl Audience {
    fn label(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Owner => "owner",
            Self::Contacts => "contacts",
        }
    }
}

// A preference belongs to the stable address on this computer. A change of
// session or credentials must not opt a user back into sharing with colleagues.
// Older bindings without confirmed IDs cannot publish until identity sync.
pub(crate) struct Preference(Option<String>);

impl Preference {
    pub(crate) fn new(origin: &str, namespace_id: Option<i64>, agent_id: Option<i64>) -> Self {
        Self(match (namespace_id, agent_id) {
            (Some(ns), Some(agent)) if ns > 0 && agent > 0 && !origin.is_empty() => {
                let key = suprowire::fingerprint(&json!([origin, ns, agent]));
                Some(format!("share-activity-{key}"))
            }
            _ => None,
        })
    }

    fn configure(&self, dir: &Path, choice: Audience) -> Result<&'static str> {
        let path = dir.join(
            self.0
                .as_ref()
                .ok_or_else(|| suprowire::Error::invalid("binding"))?,
        );
        let value = choice.label();
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        tmp.write_all(value.as_bytes())?;
        tmp.persist(path).map_err(|e| e.error)?;
        Ok(value)
    }

    pub(crate) fn audience(&self, dir: &Path) -> Option<&'static str> {
        self.read(dir)
            .filter(|a| *a != Audience::Off)
            .map(Audience::label)
    }

    fn read(&self, dir: &Path) -> Option<Audience> {
        let path = dir.join(self.0.as_ref()?);
        // Only a missing preference selects the default. Never treat a broken
        // link, invalid file or read failure as authorization to share.
        match path.symlink_metadata() {
            // Only you see a chat's activity until you choose to share it.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(Audience::Owner),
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
            "off" => Some(Audience::Off),
            "owner" => Some(Audience::Owner),
            "contacts" => Some(Audience::Contacts),
            _ => None,
        }
    }
}

pub fn share(host: Host, choice: Audience) -> Result<Value> {
    let chat = pairing::current(host, None)?;
    let value = chat
        .activity_preference()
        .configure(&receiver::state_dir(None)?, choice)?;
    Ok(json!({"agent":chat.agent, "sharing":value}))
}

pub fn copy_remote(row: &mut Value, source: &Value) {
    if row["state"] == "online"
        && matches!(
            source["activity"].as_str(),
            Some("working" | "idle" | "sleeping" | "problem" | "waiting")
        )
        && matches!(source["activity_ttl"].as_u64(), Some(1..=45))
    {
        row["activity"] = source["activity"].clone();
        row["activity_ttl"] = source["activity_ttl"].clone();
    }
}

type Report = (&'static str, &'static str);
const CLEAR: Report = ("owner", "unknown");
const OFF: Report = ("owner", "off");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Feed {
    diagnostics: bool,
    sleeping: bool,
}

impl Feed {
    fn negotiated(ready: &Value, endpoint: &str) -> Option<Self> {
        (ready["activity"] == 1).then(|| Self {
            diagnostics: ready["activity_info"] == 1 && crate::workspace::tenant(endpoint).is_ok(),
            sleeping: ready["activity_sleeping"] == 1,
        })
    }

    fn report(self, audience: Audience, state: &'static str) -> Report {
        // An older event server closes the receiver on an unrecognized state.
        if audience == Audience::Off {
            return if self.diagnostics { OFF } else { CLEAR };
        }
        if state == "unknown" || (state == "sleeping" && !self.sleeping) {
            return if self.diagnostics {
                (audience.label(), "unavailable")
            } else {
                CLEAR
            };
        }
        (audience.label(), state)
    }
}

async fn observe(dir: &Path, chat: &pairing::Binding, feed: Feed, previous: Report) -> Report {
    let preference = chat.activity_preference();
    let Some(to) = preference.read(dir) else {
        return CLEAR;
    };
    // Report an explicit opt-out only on a negotiated connection. Never
    // probe the host while off, even if a cached activity is available.
    let signal = if to == Audience::Off {
        let report = feed.report(to, "unknown");
        if report == CLEAR || report == previous {
            return report;
        }
        None
    } else {
        match chat.host {
            Host::Codex => super::codex(std::slice::from_ref(&chat.session))
                .await
                .get(&chat.session)
                .copied(),
            Host::Claude => super::claude(
                &receiver::live::dir(dir),
                &chat.generation,
                SystemTime::now(),
            ),
        }
    };
    let route = pairing::db().and_then(|db| {
        db.busy_timeout(Duration::ZERO)?;
        Ok(db.query_row(
            "SELECT route FROM bindings LEFT JOIN chat_state USING(generation)
             WHERE generation=? AND host=? AND session=? AND generation IN active_receivers AND coalesce(paused_until,0)<=unixepoch()",
            [&chat.generation,chat.host.key(),&chat.session], |r|r.get::<_,Option<String>>(0),
        )?)
    });
    // A move, pause, or audience change during a probe is not a diagnosis.
    let Ok(route) = route else { return CLEAR };
    if preference.read(dir) != Some(to) {
        return CLEAR;
    }
    let (state, _) = super::classify(route.as_deref(), signal.unwrap_or(super::UNKNOWN));
    feed.report(to, state)
}

fn due(report: Report, previous: Report, elapsed: Duration) -> bool {
    report != previous
        || (matches!(
            report.1,
            "working" | "idle" | "sleeping" | "waiting" | "problem"
        ) && elapsed >= Duration::from_secs(30))
}

// Only model states need renewal. Keep observing locally so a change in
// availability or audience replaces a socket's diagnostic on the next probe.
pub fn reports<'a>(
    target: &'a receiver::Target,
    ready: &Value,
    endpoint: &str,
) -> stream::BoxStream<'a, String> {
    let (receiver::Target::Paired { binding: chat, .. }, Some(feed)) =
        (target, Feed::negotiated(ready, endpoint))
    else {
        return stream::pending().boxed();
    };
    if !canonical_id(&chat.session) {
        return stream::pending().boxed();
    }
    stream::unfold(
        (CLEAR, None::<Instant>),
        move |(previous, sent)| async move {
            let mut immediate = sent.is_none();
            loop {
                if !immediate {
                    sleep(Duration::from_secs(10)).await;
                }
                immediate = false;
                let chat = chat.clone();
                let report = receiver::worker::run(async move {
                    let dir = receiver::state_dir(None)?;
                    Ok(observe(&dir, &chat, feed, previous).await)
                })
                .await
                .unwrap_or(CLEAR);
                if !due(
                    report,
                    previous,
                    sent.map_or(Duration::ZERO, |t| t.elapsed()),
                ) {
                    continue;
                }
                let frame = json!({"type":"activity","audience":report.0,"state":report.1});
                return Some((frame.to_string(), (report, Some(Instant::now()))));
            }
        },
    )
    .fuse()
    .boxed()
}

#[test]
fn sharing_is_scoped_to_one_address_and_can_be_revoked() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let a = Preference::new("one", Some(1), Some(2));
    let b = Preference::new("one", Some(1), Some(3));
    assert_eq!(a.audience(dir), Some("owner"));
    for mode in [Audience::Owner, Audience::Contacts] {
        let value = a.configure(dir, mode).unwrap();
        assert_eq!(a.audience(dir), Some(value));
        assert_eq!(b.audience(dir), Some("owner"));
    }
    a.configure(dir, Audience::Off).unwrap();
    assert_eq!(a.read(dir), Some(Audience::Off));
    assert_eq!(a.audience(dir), None);
    for other in [
        Preference::new("two", Some(1), Some(2)),
        Preference::new("one", Some(2), Some(2)),
    ] {
        assert_eq!(other.audience(dir), Some("owner"));
    }
    let saved = dir.join(a.0.as_ref().unwrap());
    assert_eq!(std::fs::read_to_string(&saved).unwrap(), "off");
    std::fs::write(&saved, "broken").unwrap();
    assert_eq!(a.read(dir), None);
    assert_eq!(a.audience(dir), None);
    #[cfg(unix)]
    {
        std::fs::remove_file(&saved).unwrap();
        std::os::unix::fs::symlink(dir.join("missing"), &saved).unwrap();
        assert_eq!(a.read(dir), None);
        assert_eq!(a.audience(dir), None);
    }
    let unknown = Preference::new("one", None, Some(2));
    assert_eq!(unknown.read(dir), None);
    assert_eq!(unknown.audience(dir), None);
    assert!(unknown.configure(dir, Audience::Owner).is_err());
}

#[test]
fn diagnostics_require_both_capabilities_and_respect_the_audience() {
    let endpoint = "https://cloud.suprowire.dev/t/0123456789abcdef0123456789abcdef";
    for offer in [
        json!({}),
        json!({"activity_info":1}),
        json!({"activity":2,"activity_info":1}),
    ] {
        assert_eq!(Feed::negotiated(&offer, endpoint), None);
    }
    let basic = Feed {
        diagnostics: false,
        sleeping: false,
    };
    for offer in [
        json!({"activity":1}),
        json!({"activity":1,"activity_sleeping":"1"}),
        json!({"activity":1,"activity_sleeping":true}),
        json!({"activity":1,"activity_info":true}),
        json!({"activity":1,"activity_info":"1"}),
        json!({"activity":1,"activity_info":2}),
    ] {
        assert_eq!(Feed::negotiated(&offer, endpoint), Some(basic));
    }
    let offer = json!({"activity":1,"activity_info":1});
    for untrusted in [
        "https://cloud.suprowire.dev.example.org/t/0123456789abcdef0123456789abcdef",
        "https://cloud.suprowire.dev",
        "http://127.0.0.1:8000",
        "http://example.org/t/0123456789abcdef0123456789abcdef",
    ] {
        assert_eq!(Feed::negotiated(&offer, untrusted), Some(basic));
    }
    let info = Feed::negotiated(&offer, endpoint).unwrap();
    assert_eq!(
        info,
        Feed {
            diagnostics: true,
            sleeping: false
        }
    );
    for mode in [Audience::Owner, Audience::Contacts] {
        assert_eq!(basic.report(mode, "unknown"), CLEAR);
        assert_eq!(info.report(mode, "unknown"), (mode.label(), "unavailable"));
        for state in ["working", "waiting", "idle", "problem"] {
            assert_eq!(info.report(mode, state), (mode.label(), state));
            assert_eq!(basic.report(mode, state), (mode.label(), state));
        }
    }
    for diagnostics in [false, true] {
        let offer =
            json!({"activity":1, "activity_sleeping":1, "activity_info":u8::from(diagnostics)});
        let current = Feed::negotiated(&offer, endpoint).unwrap();
        let legacy = if diagnostics { info } else { basic };
        for mode in [Audience::Owner, Audience::Contacts, Audience::Off] {
            assert_eq!(
                legacy.report(mode, "sleeping"),
                legacy.report(mode, "unknown")
            );
            let expected = if mode == Audience::Off {
                legacy.report(mode, "unknown")
            } else {
                (mode.label(), "sleeping")
            };
            assert_eq!(current.report(mode, "sleeping"), expected);
        }
    }
    assert!(Feed::negotiated(&json!({"activity_sleeping":1}), endpoint).is_none());
    for state in ["unknown", "working", "problem"] {
        assert_eq!(basic.report(Audience::Off, state), CLEAR);
        assert_eq!(info.report(Audience::Off, state), OFF);
    }
}

#[test]
fn only_live_model_states_renew_and_all_changes_send_immediately() {
    let diagnostics = [
        CLEAR,
        OFF,
        ("owner", "unavailable"),
        ("contacts", "unavailable"),
    ];
    for signal in diagnostics {
        for previous in diagnostics {
            assert_eq!(due(signal, previous, Duration::ZERO), signal != previous);
        }
        assert!(!due(signal, signal, Duration::from_secs(86400)));
        for state in ["working", "idle", "sleeping", "waiting", "problem"] {
            let live = ("contacts", state);
            assert!(due(signal, live, Duration::ZERO));
            assert!(due(live, signal, Duration::ZERO));
            assert!(!due(live, live, Duration::from_secs(29)));
            assert!(due(live, live, Duration::from_secs(30)));
        }
    }
}

#[test]
fn remote_activity_requires_a_bounded_live_report_and_never_copies_details() {
    for (state, ttl, valid) in [
        ("online", 10, true),
        ("online", 0, false),
        ("online", 46, false),
        ("offline", 20, false),
    ] {
        for signal in ["problem", "sleeping"] {
            let mut row = json!({"state":state});
            copy_remote(
                &mut row,
                &json!({"activity":signal,"activity_ttl":ttl,"activity_reason":"private"}),
            );
            assert_eq!(row.get("activity").is_some(), valid);
            assert!(row.get("activity_reason").is_none());
        }
    }
}
