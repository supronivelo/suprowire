//! Ask the local app to load the existing queue. Never send message text
//! through the URL or issue a second queue/add, turn/start or turn/interrupt.
use std::{process::Stdio, time::Duration};
use tokio::{
    process::{Child, Command},
    time::{Instant, sleep},
};

const STARTUP: Duration = Duration::from_secs(30);

pub(super) fn opener(session: &str) -> Option<Command> {
    if !suprowire::canonical_id(session) || !super::super::primary::desktop(session) {
        return None;
    }
    let mut command = if cfg!(target_os = "macos") {
        let mut open = Command::new("open");
        open.arg("-g");
        open
    } else if cfg!(target_os = "linux")
        && ["WAYLAND_DISPLAY", "DISPLAY"]
            .iter()
            .any(|key| std::env::var_os(key).is_some_and(|display| !display.is_empty()))
    {
        // GIO asks the registered URI handler. Avoid a web browser fallback
        // on desktops with no handler for codex://.
        let mut gio = Command::new("gio");
        gio.arg("open");
        gio
    } else {
        return None;
    };
    command
        .arg(format!("codex://threads/{session}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Some(command)
}

/// Launch success only means the OS accepted the link. Leave the thread
/// alone as soon as a writer is possible, even if the opener is still
/// running. Dropping the child must never terminate a launched application.
pub(super) async fn claimed(
    mut child: Child,
    free: impl Fn() -> bool,
    present: impl Fn() -> bool,
) -> bool {
    let deadline = Instant::now() + STARTUP;
    loop {
        if !free() {
            return true;
        }
        if !present()
            || Instant::now() >= deadline
            || matches!(child.try_wait(), Ok(Some(s)) if !s.success())
        {
            return false;
        }
        sleep(Duration::from_millis(250)).await;
    }
}
