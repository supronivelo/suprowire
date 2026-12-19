//! Claude Desktop stops a chat's process when it restarts or needs memory,
//! and starts it again only when the chat is opened. A paired chat's monitor
//! records the chat's Desktop ID. While the chat is closed the service holds
//! its mail. It then opens the chat with a `claude://` link, and the chat's
//! own monitor takes the mail. The link brings Claude to the front on the
//! chat, so the service waits until nobody is using the computer.
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    process::Stdio,
    time::{Duration, Instant},
};
use suprowire::Result;
use tokio::{process::Command, time::timeout};

/// How long a chat must be closed before the service opens it. A plugin
/// reload restarts the monitor within seconds.
pub const CLOSED: i64 = 15;
/// Attempts until the chat runs again: at once, then after 2, 4, 8, 16 and
/// 32 minutes.
pub const TRIES: i64 = 6;
/// Nobody touched the keyboard or mouse for this long.
const AWAY: Duration = Duration::from_secs(180);

/// Claude Desktop's own form of a chat ID in its links.
pub fn chat_id(id: &str) -> bool {
    id.strip_prefix("local_").is_some_and(|rest| {
        (1..=64).contains(&rest.len())
            && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// The chat runs: remember its Desktop ID for this paired session, so the
/// service can open it after a later close. Returns false while the session
/// is not paired.
pub fn remember(conn: &Connection, session: &str, chat: &str) -> Result<bool> {
    let paired = conn
        .prepare_cached("SELECT 1 FROM bindings WHERE host='claude' AND session=?")?
        .exists([session])?;
    if !paired || !chat_id(chat) {
        return Ok(paired);
    }
    conn.execute(
        "INSERT INTO desktop_chats(session,chat) VALUES(?,?)
         ON CONFLICT(session) DO UPDATE SET chat=excluded.chat,closed=NULL,opened=NULL,tries=0",
        params![session, chat],
    )?;
    // Forget chats whose pairing ended.
    conn.execute(
        "DELETE FROM desktop_chats WHERE session NOT IN
         (SELECT session FROM bindings WHERE host='claude' AND session IS NOT NULL)",
        [],
    )?;
    Ok(true)
}

/// The same session now runs in a terminal. Its old Desktop chat is not opened.
pub fn forget(conn: &Connection, session: &str) -> Result<()> {
    conn.execute("DELETE FROM desktop_chats WHERE session=?", [session])?;
    Ok(())
}

// Mail waits, the chat has been closed for a while, it was not opened
// lately, attempts remain and no terminal took the session over.
const DUE: &str = "session=?1 AND tries<?3 AND closed<=?2-?4
    AND coalesce(opened,0)<=?2-CASE WHEN tries=0 THEN 0 ELSE 60<<tries END
    AND EXISTS(SELECT 1 FROM waiting_notices WHERE host='claude' AND session=?1)
    AND NOT EXISTS(SELECT 1 FROM bindings JOIN chat_state USING(generation)
        WHERE host='claude' AND session=?1 AND route='monitor_unverified')";

/// Whether the chat may be opened now. Reads, and writes only when it first
/// finds the chat closed with mail waiting.
pub fn due(conn: &Connection, session: &str, now: i64) -> Result<bool> {
    let open = conn
        .prepare_cached(
            "SELECT closed IS NULL FROM desktop_chats WHERE session=?1
               AND EXISTS(SELECT 1 FROM waiting_notices WHERE host='claude' AND session=?1)",
        )?
        .query_row([session], |r| r.get::<_, bool>(0))
        .optional()?;
    match open {
        None => Ok(false),
        Some(true) => {
            conn.execute(
                "UPDATE desktop_chats SET closed=? WHERE session=? AND closed IS NULL",
                params![now, session],
            )?;
            Ok(false)
        }
        Some(false) => Ok(conn
            .prepare_cached(&format!("SELECT 1 FROM desktop_chats WHERE {DUE}"))?
            .exists(params![session, now, TRIES, CLOSED])?),
    }
}

/// Take one attempt if the chat is still due, and return its current ID.
/// A new monitor, an acknowledgement, a pause or a terminal in between wins.
pub fn claim(conn: &Connection, session: &str, now: i64) -> Result<Option<String>> {
    Ok(conn
        .prepare_cached(&format!(
            "UPDATE desktop_chats SET opened=?2,tries=tries+1 WHERE {DUE} RETURNING chat"
        ))?
        .query_row(params![session, now, TRIES, CLOSED], |r| {
            r.get::<_, String>(0)
        })
        .optional()?
        .filter(|chat| chat_id(chat)))
}

/// The service could not open the chat. Status asks the person to open it.
pub fn failed(conn: &Connection, session: &str, chat: &str) -> Result<()> {
    conn.execute(
        "UPDATE desktop_chats SET tries=max(tries,?) WHERE session=? AND chat=?",
        params![TRIES, session, chat],
    )?;
    Ok(())
}

/// Whether mail waits for a closed chat that the service no longer opens.
pub fn given_up(conn: &Connection, session: &str) -> Result<bool> {
    Ok(conn
        .prepare_cached(
            "SELECT 1 FROM desktop_chats WHERE session=?1 AND tries>=?2
               AND EXISTS(SELECT 1 FROM waiting_notices WHERE host='claude' AND session=?1)",
        )?
        .exists(params![session, TRIES])?)
}

/// Whether the person is away from this computer, checked at most every
/// ten seconds.
#[derive(Default)]
pub struct Presence {
    checked: Option<Instant>,
    away: bool,
}

impl Presence {
    pub async fn away(&mut self) -> bool {
        if self
            .checked
            .is_none_or(|at| at.elapsed() >= Duration::from_secs(10))
        {
            // Where the system does not report it, open at once.
            self.away = idle().await.is_none_or(|idle| idle >= AWAY);
            self.checked = Some(Instant::now());
        }
        self.away
    }
}

/// How long nobody has used the keyboard or mouse, if the system says.
async fn idle() -> Option<Duration> {
    let output = |mut command: Command| async move {
        command
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let out = timeout(Duration::from_secs(5), command.output())
            .await
            .ok()?
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    };
    if cfg!(target_os = "macos") {
        let mut command = Command::new("ioreg");
        command.args(["-c", "IOHIDSystem", "-d", "4", "-r", "-k", "HIDIdleTime"]);
        hid_idle(&output(command).await?)
    } else if cfg!(target_os = "linux") {
        let user = std::env::var("USER").ok().filter(|u| !u.is_empty())?;
        let mut command = Command::new("loginctl");
        command.args(["show-user", &user, "-p", "IdleHint", "-p", "IdleSinceHint"]);
        logind_idle(&output(command).await?, now())
    } else {
        None
    }
}

/// macOS reports nanoseconds since the last input.
pub fn hid_idle(out: &str) -> Option<Duration> {
    let line = out.lines().find(|l| l.contains("\"HIDIdleTime\""))?;
    let value = line.split('=').nth(1)?.trim();
    Some(Duration::from_nanos(value.parse().ok()?))
}

/// logind keeps the idle state the desktop reports. A desktop that never
/// reported it leaves the time of the last change at zero.
pub fn logind_idle(out: &str, now: i64) -> Option<Duration> {
    let value = |key: &str| {
        out.lines()
            .find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
            .map(str::trim)
    };
    let since: i64 = value("IdleSinceHint")?.parse().ok()?;
    if since <= 0 {
        return None;
    }
    Some(match value("IdleHint")? {
        "yes" => Duration::from_secs((now - since / 1_000_000).max(0) as u64),
        _ => Duration::ZERO,
    })
}

/// Ask Claude Desktop to open the chat, starting the app if needed. Its
/// process starts, and the chat's own monitor delivers the mail.
pub fn open(session: String, chat: String) {
    if !chat_id(&chat) {
        return;
    }
    let url = format!("claude://code/continue?session={chat}");
    let mut command = if cfg!(target_os = "macos") {
        let mut command = Command::new("open");
        command.args(["-g", &url]);
        command
    } else if cfg!(target_os = "linux") {
        let mut command = Command::new("xdg-open");
        command.arg(&url);
        command
    } else {
        return;
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    tokio::spawn(async move {
        let opened = match command.spawn() {
            Ok(mut child) => match timeout(Duration::from_secs(30), child.wait()).await {
                Ok(Ok(status)) => status.success(),
                Ok(Err(_)) => false,
                // Some openers wait for the app. It received the link.
                Err(_) => true,
            },
            Err(_) => false,
        };
        if !opened {
            eprintln!("SuproWire could not open a Claude Desktop chat for its mail.");
            if let Ok(conn) = super::db() {
                let _ = failed(&conn, &session, &chat);
            }
        }
    });
}

/// One step for a paired Claude session that the service holds. Opens its
/// closed Desktop chat when that is due and nobody uses the computer.
pub async fn attempt(conn: &Connection, session: &str, presence: &mut Presence) -> Result<()> {
    if !due(conn, session, now())? || !presence.away().await {
        return Ok(());
    }
    let Some(chat) = claim(conn, session, now())? else {
        return Ok(());
    };
    // The chat may have started while the person was checked.
    if !super::claude_cli::occupied(session)? {
        open(session.into(), chat);
    }
    Ok(())
}
