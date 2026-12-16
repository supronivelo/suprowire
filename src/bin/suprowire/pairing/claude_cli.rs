//! Only a terminal monitor identifies a Claude CLI pairing. Desktop, work
//! senders and unknown legacy sessions never opt in by absence of a process.
use super::{Binding, Host, db, receiver, stopped};
use crate::install;
use rusqlite::params;
use serde_json::{Value, json};
use std::{
    env,
    fs::{File, TryLockError},
    io::Read,
    path::PathBuf,
    process::Stdio,
    time::Duration,
};
use suprowire::{Error, Result, canonical_id, files};
use tokio::{process::Command, time::timeout};

pub const NOTICE: &str = "SUPROWIRE_CLAUDE_NOTICE";

pub fn has_pairing() -> Result<bool> {
    Ok(db()?
        .prepare(
            "SELECT 1 FROM bindings JOIN chat_state USING(generation)
         WHERE host='claude' AND session IS NOT NULL AND route='monitor_unverified'
         AND generation IN active_receivers",
        )?
        .exists([])?)
}

pub fn terminal(binding: &Binding) -> Result<bool> {
    Ok(db()?
        .prepare(
            "SELECT 1 FROM bindings JOIN chat_state USING(generation)
         WHERE generation=? AND host='claude' AND session=? AND route='monitor_unverified'",
        )?
        .exists(params![binding.generation, binding.session])?)
}

fn settings(binding: &Binding) -> Result<PathBuf> {
    if !canonical_id(&binding.generation) {
        return Err(Error::invalid("binding generation"));
    }
    Ok(receiver::state_dir(None)?.join(format!("claude-config-{}", binding.generation)))
}

pub fn remember(conn: &rusqlite::Connection, binding: &Binding) -> Result<()> {
    // Preserve custom CLI profiles independently of the login service's
    // environment. A plain installation uses the user's normal Claude home.
    let config = env::var_os("CLAUDE_CONFIG_DIR").filter(|dir| !dir.is_empty());
    let path = settings(binding)?;
    if let Some(dir) = config {
        let dir = std::path::absolute(dir)?;
        install::text(&path, super::path_str(&dir)?)?;
    } else if path.try_exists()? {
        std::fs::remove_file(path)?;
    }
    binding.set_route(conn, "monitor_unverified")
}

// A monitor holds a shared lease before trying to take the mailbox lock.
// The daemon holds an exclusive lease only during a headless turn.
fn lease(session: &str) -> Result<File> {
    if !canonical_id(session) {
        return Err(Error::invalid("Claude session"));
    }
    files::receiver_file(&receiver::state_dir(None)?.join(format!("claude-live-{session}.lock")))
}

pub async fn foreground(session: &str) -> Result<File> {
    let file = lease(session)?;
    loop {
        match file.try_lock_shared() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) => tokio::time::sleep(Duration::from_millis(200)).await,
            Err(TryLockError::Error(e)) => return Err(e.into()),
        }
    }
}

pub fn occupied(session: &str) -> Result<bool> {
    let file = lease(session)?;
    Ok(match file.try_lock() {
        Ok(()) => false,
        // An exclusive lock is our own background turn, not a foreground
        // process. Keep that socket until the delivery finishes.
        Err(TryLockError::WouldBlock) => match file.try_lock_shared() {
            Ok(()) => true,
            Err(TryLockError::WouldBlock) => false,
            Err(TryLockError::Error(e)) => return Err(e.into()),
        },
        Err(TryLockError::Error(e)) => return Err(e.into()),
    })
}

pub struct Wake {
    _lease: File,
    command: Command,
}

impl Wake {
    pub fn prepare(binding: &Binding, mid: &str) -> Result<Self> {
        let session = &binding.session;
        let file = lease(session)?;
        file.try_lock().map_err(|_| stopped())?;
        if !canonical_id(mid) || !terminal(binding)? {
            return Err(stopped());
        }
        let project = PathBuf::from(db()?.query_row(
            "SELECT project FROM bindings WHERE generation=? AND host='claude' AND session=?",
            params![binding.generation, session],
            |row| row.get::<_, String>(0),
        )?);
        if !project.is_absolute() || !project.is_dir() || project.canonicalize()? != project {
            return Err(Error::invalid("Claude project directory"));
        }
        let mut command = Command::new(install::claude_program()?);
        let path = settings(binding)?;
        if path.try_exists()? {
            let mut config = String::new();
            files::open(&path, false)?.read_to_string(&mut config)?;
            let dir = PathBuf::from(config);
            if !dir.is_absolute() || !dir.is_dir() {
                return Err(Error::invalid("Claude configuration directory"));
            }
            command.env("CLAUDE_CONFIG_DIR", dir);
        }
        // Never put a sender, subject, preview or body on the command line.
        // Use the host-supplied session identity in MCP, never a spoofed ID.
        let config = json!({"mcpServers":{"plugin_suprowire_suprowire":{
            "command":env::current_exe()?, "args":["mcp","--paired","claude"],
            "env":{(NOTICE):mid, "SUPROWIRE_STATE_DIR":receiver::state_dir(None)?}
        }}});
        command
            .current_dir(project)
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("CLAUDE_CODE_ENTRYPOINT")
            .env_remove("CLAUDECODE")
            .env_remove("CODEX_THREAD_ID")
            .args([
                "--print",
                "--resume",
                session,
                "--restricted",
                "--disable-slash-commands",
                "--tools",
                "",
                "--permission-mode",
                "dontAsk",
                "--permission-prompts",
                "none",
                "--strict-mcp-config",
                "--mcp-config",
                &config.to_string(),
                "--allowedTools",
                "mcp__plugin_suprowire_suprowire__suprowire_incoming,mcp__plugin_suprowire_suprowire__suprowire_respond",
                "--disallowedTools",
                "mcp__claude-artifacts,Advisor",
                "--output-format",
                "json",
            ])
            .arg(format!("SuproWire ✉ {mid}"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        Ok(Self {
            _lease: file,
            command,
        })
    }

    pub async fn run(mut self, binding: &Binding, mid: &str) -> Result<bool> {
        if !binding.can_deliver(mid, Host::Claude, &binding.session)? || !terminal(binding)? {
            return Err(stopped());
        }
        let output = timeout(Duration::from_secs(120), self.command.output()).await;
        // A CLI exit status alone is not a handoff. Require both the original
        // session ID and an actual acknowledgement through the paired tool.
        if let Ok(Ok(out)) = output
            && out.status.success()
            && let Ok(result) = serde_json::from_slice::<Value>(&out.stdout)
            && result["session_id"] == binding.session
            && result["is_error"] == false
            && db()?
                .prepare(
                    "SELECT 1 FROM notice_handoffs WHERE generation=? AND mid=?
                    AND host='claude' AND session=? AND acknowledged=1",
                )?
                .exists(params![binding.generation, mid, binding.session])?
        {
            return Ok(true);
        }
        Err(Error::local(
            "claude_resume_failed",
            "Claude did not confirm processing in the paired session.",
        ))
    }
}
