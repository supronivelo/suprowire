//! One update policy per installed client, independent of the number of chats.
//! A server can advertise a version. Only a signed SuproWire release can supply code.
mod release;

use crate::{client, install, pairing, receiver};
use clap::ValueEnum;
use futures_util::{StreamExt, stream};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::Read,
    os::unix::{fs::MetadataExt, process::CommandExt},
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use suprowire::{Error, Result, VERSION, files};
use tokio::{sync::RwLock, time::sleep};

const INTERVAL: u64 = 300;
pub static HANDOFF: RwLock<()> = RwLock::const_new(());

#[derive(Clone, Copy, ValueEnum, PartialEq, Eq)]
pub enum Action {
    /// Compare versions without installing anything.
    Check,
    /// Install the matching signed release once.
    Now,
    /// Enable automatic updates and check now.
    Auto,
    /// Stop automatic version checks and installations.
    Off,
}

#[derive(Serialize, Deserialize)]
struct State {
    automatic: bool,
    #[serde(default)]
    checked: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    target: Option<String>,
    status: String,
}

fn state_path() -> Result<PathBuf> {
    Ok(receiver::state_dir(None)?.join("updates.json"))
}

pub fn lock() -> Result<fs::File> {
    receiver::lock(&receiver::state_dir(None)?.join("update.lock"))
        .map_err(|_| Error::local("update_busy", "Another installation or update is running."))
}

impl State {
    fn load() -> Result<Self> {
        let path = state_path()?;
        if !path.try_exists()? {
            return Ok(Self {
                automatic: true,
                checked: 0,
                target: None,
                status: "unchecked".into(),
            });
        }
        serde_json::from_reader(files::open(&path, false)?.take(4096))
            .map_err(|_| Error::invalid("local update settings"))
    }

    fn save(&self) -> Result<()> {
        install::text(&state_path()?, &json!(self).to_string())
    }

    fn report(&self) -> Value {
        let mut v = json!(self);
        v.as_object_mut().unwrap().remove("checked");
        v["version"] = if self.status == "installed" {
            json!(self.target)
        } else {
            json!(VERSION)
        };
        v
    }

    fn due(&self, now: u64) -> bool {
        self.automatic
            && (self.checked == 0 || now < self.checked || now - self.checked >= INTERVAL)
    }
}

pub fn notice() -> Option<Value> {
    let state = State::load().ok()?;
    if state.automatic
        && state.target.as_deref() != Some(VERSION)
        && !matches!(
            state.status.as_str(),
            "unchecked" | "current" | "installed" | "unconfigured"
        )
    {
        Some(state.report())
    } else {
        None
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn stable(s: &str) -> Option<[u32; 3]> {
    let mut parts = s.split('.');
    let mut version = [0; 3];
    for n in &mut version {
        let part = parts.next()?;
        *n = part.parse().ok()?;
        if n.to_string() != part {
            return None;
        }
    }
    parts.next().is_none().then_some(version)
}

fn advertised(health: Value) -> Result<String> {
    if health["service"] != "suprowire" || health["status"] != "ok" || health["api"] != 1 {
        return Err(client::bad_response());
    }
    health["version"]
        .as_str()
        .filter(|v| stable(v).is_some())
        .map(str::to_owned)
        .ok_or_else(client::bad_response)
}

// All servers share one executable. A staged deployment or an unreachable
// server cannot silently upgrade the clients of unrelated accounts.
fn target(reports: Vec<Result<String>>) -> std::result::Result<String, &'static str> {
    let versions = reports
        .into_iter()
        .collect::<Result<Vec<_>>>()
        .map_err(|_| "server_unavailable")?;
    let first = versions.first().ok_or("unconfigured")?;
    if versions.iter().any(|v| v != first) {
        return Err("servers_disagree");
    }
    Ok(first.clone())
}

fn installed() -> Result<PathBuf> {
    Ok(Managed::current()?.path)
}

/// Record the inode while it still names this process. After an atomic
/// replacement current_exe() may point at the new image or a deleted file.
pub struct Managed {
    path: PathBuf,
    original: (u64, u64),
}

impl Managed {
    fn path() -> Option<PathBuf> {
        Some(env::home_dir()?.join(".local/bin/suprowire"))
    }

    pub fn current() -> Result<Self> {
        let path = Self::path().ok_or_else(|| Error::invalid("home directory"))?;
        let info = path.symlink_metadata()?;
        if !info.is_file()
            || !files::private(&info)
            || identity(&info) != identity(&env::current_exe()?.metadata()?)
        {
            return Err(Error::local(
                "unmanaged",
                "Run the installed SuproWire client to update it.",
            ));
        }
        Ok(Self {
            path,
            original: identity(&info),
        })
    }

    // A second installer can acquire the lock as soon as exec succeeds.
    // Compare against the inode selected under the lock, even if the path
    // already names another executable by the time the new process starts.
    pub fn after_exec(original: (u64, u64)) -> Option<Self> {
        let path = Self::path()?;
        (env::args_os().next()? == path).then_some(Self { path, original })
    }

    fn replacement(&self) -> Option<(u64, u64)> {
        let info = self.path.symlink_metadata().ok()?;
        let next = identity(&info);
        (info.is_file() && files::private(&info) && next != self.original).then_some(next)
    }

    pub fn replaced(&self) -> bool {
        self.replacement().is_some()
    }

    /// Never switch during plugin refresh. A failed exec leaves the current
    /// process running and the next safe boundary can try again.
    pub fn reload(&self, configure: impl FnOnce(&mut std::process::Command, (u64, u64))) {
        let Ok(_guard) = lock() else { return };
        if let Some(next) = self.replacement() {
            let mut command = std::process::Command::new(&self.path);
            command.args(env::args_os().skip(1));
            configure(&mut command, next);
            let err = command.exec();
            eprintln!("SuproWire reload failed: {err}");
        }
    }
}

fn identity(info: &fs::Metadata) -> (u64, u64) {
    (info.dev(), info.ino())
}

async fn check(state: &mut State, apply: bool) -> Result<()> {
    state.target = None;
    let reports = stream::iter(pairing::origins()?)
        .map(|url| async move { advertised(client::health(&url).await?) })
        .buffer_unordered(4)
        .collect()
        .await;
    let version = match target(reports) {
        Ok(v) => v,
        Err(reason) => {
            state.status = reason.into();
            return Ok(());
        }
    };
    state.target = Some(version.clone());
    let local = stable(VERSION).ok_or_else(|| Error::invalid("client version"))?;
    let remote = stable(&version).ok_or_else(|| Error::invalid("server version"))?;
    state.status = if remote == local {
        "current"
    } else if remote < local {
        "server_older"
    } else if !apply {
        "available"
    } else {
        release::apply(&version, &installed()?).await?;
        "installed"
    }
    .into();
    Ok(())
}

async fn execute(action: Option<Action>) -> Result<Value> {
    let _guard = lock()?;
    let mut state = State::load()?;
    if action.is_none() && !state.due(now()) {
        return Ok(state.report());
    }
    if action == Some(Action::Off) {
        state.automatic = false;
        state.status = "off".into();
        state.target = None;
        state.save()?;
        return Ok(state.report());
    }
    if action == Some(Action::Auto) {
        state.automatic = true
    }
    let apply = action != Some(Action::Check);
    let result = check(&mut state, apply).await;
    if apply {
        state.checked = now();
        if let Err(e) = &result {
            state.status = e.code.clone()
        }
        state.save()?;
    }
    result?;
    Ok(state.report())
}

pub async fn run(action: Action) -> Result<Value> {
    execute(Some(action)).await
}

// Receivers drive installation. Other managed processes only follow replacements.
// The per-device lock also prevents a second supervisor installing concurrently.
pub fn watch() {
    let Ok(image) = Managed::current() else {
        return;
    };
    tokio::spawn(async move {
        loop {
            sleep(Duration::from_secs(15)).await;
            if image.replaced() {
                let _idle = HANDOFF.write().await;
                image.reload(|_, _| {});
                continue;
            }
            if State::load().is_ok_and(|s| s.due(now()))
                && let Err(e) = execute(None).await
                && e.code != "update_busy"
            {
                eprintln!("SuproWire update: {e}");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_stable_version_on_all_servers_is_eligible() {
        assert!(stable("0.11.0").unwrap() > stable("0.9.9").unwrap());
        for v in [
            "1.0",
            "1.0.0-beta",
            "01.2.3",
            "1.+2.3",
            "1.2.3/path",
            "1.2.3\n",
            "v1.2.3",
            "1.2.3.4",
        ] {
            assert!(stable(v).is_none());
        }
        let report = || json!({"service":"suprowire","status":"ok","version":"2.0.0","api":1});
        let mut bad = report();
        bad["service"] = json!("other");
        assert!(advertised(bad).is_err());
        assert_eq!(target(vec![]), Err("unconfigured"));
        assert_eq!(
            target(vec![advertised(report()), Err(client::bad_response())]),
            Err("server_unavailable")
        );
        assert_eq!(
            target(vec![advertised(report()), Ok("1.0.0".into())]),
            Err("servers_disagree")
        );
        assert_eq!(
            target(vec![advertised(report()), advertised(report())]).unwrap(),
            "2.0.0"
        );
    }

    #[test]
    fn automatic_checks_are_throttled_and_an_opt_out_survives_restarts() {
        let mut state = State {
            automatic: true,
            checked: 1,
            target: None,
            status: "current".into(),
        };
        assert!(!state.due(INTERVAL));
        assert!(state.due(INTERVAL + 1));
        state.automatic = false;
        let restored: State = serde_json::from_value(json!(state)).unwrap();
        assert!(!restored.due(INTERVAL * 10));
    }
}
