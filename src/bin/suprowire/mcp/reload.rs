//! Follow the installed binary on the same stdio connection. Never replay a
//! frame or put request bodies, credentials or capabilities in the handoff.
use super::{Session, widget};
use crate::{pairing::notice::MAX_READERS, updates::Managed};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use serde::{Deserialize, Serialize};
use std::{env, fs::File, io, os::fd::AsFd, process};
use tokio::io::{AsyncRead, BufReader};

const RESUME: &str = "SUPROWIRE_MCP_RESUME_V1";
type Input = BufReader<Box<dyn AsyncRead + Send + Unpin>>;

// Keep only the negotiated UI mode and the bounded local reader registrations.
// The host and process must match. Every tool still resolves its own session.
// Keep V1 readable across releases. Give future fields serde defaults.
#[derive(Serialize, Deserialize)]
struct State {
    pid: u32,
    host: String,
    image: (u64, u64),
    initialized: bool,
    ui: widget::Support,
    unscoped_view: bool,
    readers: Vec<(String, bool)>,
    /// Hash of the tool catalog the host listed. Older releases had none.
    #[serde(default)]
    tools: Option<String>,
}

async fn restore(session: &mut Session) -> Option<Managed> {
    let host = session.paired?;
    if let Ok(raw) = env::var(RESUME)
        && let Ok(state) = serde_json::from_str::<State>(&raw)
        && state.pid == process::id()
        && state.host == host.key()
        && state.readers.len() <= MAX_READERS
    {
        session.initialized = state.initialized;
        // An update can add tools, such as file transfers. Ask the host to
        // list them again instead of waiting for the chat to restart.
        session.tools_changed =
            state.initialized && state.tools.as_deref() != Some(session.catalog().as_str());
        session.legacy_ui = state.ui;
        session.unscoped_view = state.unscoped_view;
        if !state.readers.is_empty()
            && let Ok(dir) = crate::receiver::state_dir(None)
        {
            session.readers.restore(host, state.readers, &dir).await;
        }
        return Managed::after_exec(state.image);
    }
    Managed::current().ok()
}

pub(super) async fn input(session: &mut Session) -> io::Result<(Input, Option<Managed>)> {
    let Some(image) = restore(session).await else {
        return Ok((BufReader::new(Box::new(tokio::io::stdin())), None));
    };
    // std::io::Stdin has a second, invisible read-ahead buffer. Read a
    // close-on-exec duplicate directly so BufReader owns all prefetched bytes.
    let fd = io::stdin().as_fd().try_clone_to_owned()?;
    let file = tokio::fs::File::from_std(File::from(fd));
    Ok((BufReader::new(Box::new(file)), Some(image)))
}

/// Poll without consuming bytes. An idle chat notices an upgrade within
/// 15 seconds, and a request waking it sooner is still in the kernel pipe.
pub(super) async fn ready() -> io::Result<bool> {
    tokio::task::spawn_blocking(|| {
        let stdin = io::stdin();
        let mut fds = [PollFd::new(&stdin, PollFlags::IN)];
        let timeout = Timespec {
            tv_sec: 15,
            tv_nsec: 0,
        };
        match poll(&mut fds, Some(&timeout)) {
            Ok(n) => Ok(n != 0),
            Err(rustix::io::Errno::INTR) => Ok(false),
            Err(e) => Err(e.into()),
        }
    })
    .await?
}

pub(super) fn resume(image: &Managed, session: &Session) {
    let Some(host) = session.paired else { return };
    // A cancelled tool may still be publishing a download on a blocking thread.
    let Ok(_idle) = crate::updates::HANDOFF.try_write() else {
        return;
    };
    image.reload(|cmd, next| {
        let state = State {
            pid: process::id(),
            host: host.key().to_owned(),
            image: next,
            initialized: session.initialized,
            ui: session.legacy_ui,
            unscoped_view: session.unscoped_view,
            readers: session.readers.snapshot(),
            tools: Some(session.catalog()),
        };
        cmd.env(
            RESUME,
            serde_json::to_string(&state).expect("MCP resume state"),
        );
    });
}
