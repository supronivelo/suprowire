//! Ask the local app to load the existing queue. Never send message text
//! through the URL or issue a second queue/add, turn/start or turn/interrupt.
use crate::{codex_check::QueueClient, pairing::wake::confirmed_away};
use serde_json::json;
use std::{env, path::Path, process::Stdio, time::Duration};
use tokio::{
    process::{Child, Command},
    time::{Instant, sleep},
};

const STARTUP: Duration = Duration::from_secs(30);
const PROBE: Duration = Duration::from_millis(250);

// LaunchAgents and user services can have a smaller PATH than a shell.
// Extend the lookup before spawning so we only open the link once.
fn launcher(name: &str) -> Option<Command> {
    let path = env::var_os("PATH").unwrap_or_default();
    let paths = env::split_paths(&path).filter(|p| p.is_absolute());
    let mut command = Command::new(name);
    command.env(
        "PATH",
        env::join_paths(paths.chain([Path::new("/usr/bin").into()])).ok()?,
    );
    Some(command)
}

#[cfg(not(target_os = "linux"))]
fn platform_opener() -> Option<Command> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let mut open = launcher("open")?;
    open.arg("-g");
    Some(open)
}

#[cfg(target_os = "linux")]
fn platform_opener() -> Option<Command> {
    let graphical = ["WAYLAND_DISPLAY", "DISPLAY"]
        .iter()
        .any(|key| env::var_os(key).is_some_and(|display| !display.is_empty()));
    let groups = std::fs::read_to_string("/proc/self/cgroup").ok()?;
    if graphical && !super::super::in_receiver_service(&groups) {
        let mut gio = launcher("gio")?;
        gio.arg("open");
        return Some(gio);
    }

    // The receiver may predate the graphical login. Start a service, not
    // a scope: the user manager supplies the current display, environment
    // and umask. Keep the whole cgroup alive if gio exits before Desktop.
    let runtime = env::var_os("XDG_RUNTIME_DIR")?;
    if !Path::new(&runtime).is_absolute() {
        return None;
    }
    let home = env::home_dir()?;
    let mut runner = launcher("systemd-run")?;
    // --wait reports gio failures, but can report success for a skipped
    // condition or failed assertion. Use real pre-start checks instead.
    // Pass HOME as data, outside the systemd command syntax. Only stop
    // the waiting client on drop. Desktop belongs to the new service.
    runner
        .kill_on_drop(true)
        .args([
            "--user",
            "--wait",
            "--quiet",
            "--collect",
            "--no-ask-password",
            "--service-type=exec",
            "--property=ExitType=cgroup",
            "--property=PartOf=graphical-session.target",
            "--property=ExecStartPre=/usr/bin/test -n ${WAYLAND_DISPLAY}${DISPLAY}",
            "--property=ExecStartPre=/usr/bin/test ${HOME} = ${SUPROWIRE_WAKE_HOME}",
        ])
        .arg(format!("--setenv=SUPROWIRE_WAKE_HOME={}", home.to_str()?))
        .args(["--", "/usr/bin/gio", "open"]);
    Some(runner)
}

fn opener(session: &str) -> Option<Command> {
    if !suprowire::canonical_id(session) || !super::super::primary::desktop(session) {
        return None;
    }
    let mut command = platform_opener()?;
    command
        .arg(format!("codex://threads/{session}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Some(command)
}

pub(super) enum Handoff {
    Claimed,
    Skip,
    Fallback,
}

pub(super) async fn handoff(
    program: &Path,
    session: &str,
    held: impl Fn() -> Option<bool>,
    present: impl Fn() -> bool,
) -> Handoff {
    let Some(mut opener) = opener(session) else {
        return Handoff::Fallback;
    };
    // A transient error (including thread/queue/changed) is not evidence
    // of a foreign prompt. Retry just the read on a new connection. A
    // timeout can leave the old connection out of sync.
    for attempt in 0..2 {
        if attempt != 0 {
            sleep(PROBE).await;
        }
        let Some(mut client) = QueueClient::open(program).await else {
            continue;
        };
        // Even a background link can switch the visible conversation.
        // Leave the user's window alone and keep automatic mail processing.
        if !confirmed_away().await {
            client.close().await;
            return Handoff::Fallback;
        }
        let Some(queue) = client
            .request("thread/queue/list", json!({"threadId":session}))
            .await
        else {
            client.close().await;
            continue;
        };
        if super::verified_queue(session, &queue).is_none_or(|n| n == 0)
            || !present()
            || held() != Some(false)
        {
            client.close().await;
            return Handoff::Skip;
        }
        let launched = opener.spawn();
        client.close().await;
        if let Ok(child) = launched
            && claimed(child, held, present).await
        {
            return Handoff::Claimed;
        }
        return Handoff::Fallback;
    }
    Handoff::Fallback
}

/// A successful launcher does not prove a handoff. Require two positive
/// observations of the writer. An inconclusive probe breaks the streak and
/// can never authorize the fallback, which checks the lock independently.
async fn claimed(
    mut child: Child,
    held: impl Fn() -> Option<bool>,
    present: impl Fn() -> bool,
) -> bool {
    let mut deadline = Instant::now() + STARTUP;
    let limit = deadline + STARTUP;
    let mut seen = false;
    while present() {
        let status = held();
        if status == Some(true) && seen {
            return true;
        }
        seen = status == Some(true);
        // Give Desktop time after a slow launcher exits, up to a minute
        // overall. Dropping the child must never terminate the application.
        let now = Instant::now();
        match child.try_wait() {
            Ok(Some(exit)) if !exit.success() && status == Some(false) => break,
            Ok(None) => deadline = (now + STARTUP).min(limit),
            _ => {}
        }
        if now >= deadline {
            break;
        }
        sleep(PROBE).await;
    }
    false
}
