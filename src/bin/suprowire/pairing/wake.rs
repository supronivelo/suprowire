//! Claude Desktop stops a chat's process when it restarts or needs memory,
//! and starts it again only when the chat is opened. A paired chat's monitor
//! records the chat's Desktop ID. While the chat is closed the service holds
//! its mail. It then opens the chat with a `claude://` link, and the chat's
//! own monitor takes the mail. The link brings Claude to the front on the
//! chat, so the service waits until nobody is using the computer.
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    future::Future,
    io::ErrorKind,
    process::Stdio,
    time::{Duration, Instant},
};
use suprowire::Result;
use tokio::{process::Command, time::timeout};

/// How long a chat must be closed before the service opens it. A plugin
/// reload restarts the monitor within seconds.
pub const CLOSED: i64 = 15;
/// Attempts until the chat runs again: at once, then after 2 and 4 minutes.
/// A chat that does not start, such as one of another Claude account, then
/// waits for its person.
pub const TRIES: i64 = 3;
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

/// One attempt to open a chat, as the service took it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attempt {
    pub session: String,
    pub chat: String,
    pub opened: i64,
    pub tries: i64,
}

/// Take one attempt if the chat is still due, and return the chat's current
/// ID with it. A new monitor, an acknowledgement, a pause or a terminal in
/// between wins.
pub fn claim(conn: &Connection, session: &str, now: i64) -> Result<Option<Attempt>> {
    Ok(conn
        .prepare_cached(&format!(
            "UPDATE desktop_chats SET opened=?2,tries=tries+1 WHERE {DUE}
             RETURNING chat,opened,tries"
        ))?
        .query_row(params![session, now, TRIES, CLOSED], |r| {
            Ok(Attempt {
                session: session.into(),
                chat: r.get(0)?,
                opened: r.get(1)?,
                tries: r.get(2)?,
            })
        })
        .optional()?
        .filter(|attempt| chat_id(&attempt.chat)))
}

/// The service could not open the chat. Status asks the person to open it.
/// A chat that ran again since this attempt keeps its fresh start.
pub fn failed(conn: &Connection, attempt: &Attempt) -> Result<()> {
    conn.execute(
        "UPDATE desktop_chats SET tries=max(tries,?1),opened=NULL
         WHERE session=?2 AND chat=?3 AND opened=?4 AND tries=?5",
        params![
            TRIES,
            attempt.session,
            attempt.chat,
            attempt.opened,
            attempt.tries
        ],
    )?;
    Ok(())
}

/// Whether mail waits for a closed chat that the service no longer opens.
/// The last attempt has had a minute to start the chat.
pub fn given_up(conn: &Connection, session: &str, now: i64) -> Result<bool> {
    Ok(conn
        .prepare_cached(
            "SELECT 1 FROM desktop_chats WHERE session=?1 AND tries>=?2
               AND coalesce(opened,0)<=?3-60
               AND EXISTS(SELECT 1 FROM waiting_notices WHERE host='claude' AND session=?1)",
        )?
        .exists(params![session, TRIES, now])?)
}

/// Codex can answer privately if the system cannot confirm inactivity.
#[cfg(unix)]
pub async fn confirmed_away() -> bool {
    idle().await.is_some_and(|elapsed| elapsed >= AWAY)
}

/// Whether Claude Desktop may open a chat. Only a person at the
/// computer is remembered, for ten seconds. Each open reads the idle time
/// again, so a person who just came back stops the next one.
#[derive(Default)]
pub struct Presence {
    active_until: Option<Instant>,
}

impl Presence {
    pub async fn away(&mut self) -> bool {
        self.check(idle()).await
    }

    pub async fn check(&mut self, read: impl Future<Output = Option<Duration>>) -> bool {
        if self
            .active_until
            .is_some_and(|until| Instant::now() < until)
        {
            return false;
        }
        // Claude Desktop needs the link to receive mail even without an idle report.
        let away = read.await.is_none_or(|idle| idle >= AWAY);
        self.active_until = (!away).then(|| Instant::now() + Duration::from_secs(10));
        away
    }
}

/// The first of these programs that exists. A service's PATH may lack the
/// system's own folders.
fn first(programs: [&'static str; 2], args: &[&str]) -> impl Iterator<Item = Command> + use<> {
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    programs.into_iter().map(move |program| {
        let mut command = Command::new(program);
        command
            .args(&args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        command
    })
}

async fn output(commands: impl Iterator<Item = Command>) -> Option<String> {
    for mut command in commands {
        match timeout(Duration::from_secs(5), command.output()).await {
            Ok(Err(e)) if e.kind() == ErrorKind::NotFound => continue,
            Ok(Ok(out)) if out.status.success() => {
                return Some(String::from_utf8_lossy(&out.stdout).into_owned());
            }
            _ => return None,
        }
    }
    None
}

/// How long nobody has used the keyboard or mouse, if the system says.
async fn idle() -> Option<Duration> {
    if cfg!(target_os = "macos") {
        let args = ["-c", "IOHIDSystem", "-d", "4", "-r", "-k", "HIDIdleTime"];
        let input =
            || async { hid_idle(&output(first(["ioreg", "/usr/sbin/ioreg"], &args)).await?) };
        let display = async {
            output(first(["pmset", "/usr/bin/pmset"], &["-g", "assertions"]))
                .await
                .is_some_and(|out| display_held(&out))
        };
        watched_idle(input, display).await
    } else if cfg!(target_os = "linux") {
        let user = std::env::var("USER").ok().filter(|u| !u.is_empty())?;
        let args = ["show-user", &user, "-p", "IdleHint", "-p", "IdleSinceHint"];
        logind_idle(
            &output(first(["loginctl", "/usr/bin/loginctl"], &args)).await?,
            now(),
        )
    } else {
        None
    }
}

/// Idle time on a Mac. A video, a call or a presentation keeps the display
/// on for the person watching it. Input is read again after the display,
/// so a person who came back while that was read is not missed.
pub async fn watched_idle<I, F>(input: impl Fn() -> I, display: F) -> Option<Duration>
where
    I: Future<Output = Option<Duration>>,
    F: Future<Output = bool>,
{
    let idle = input().await?;
    if idle < AWAY {
        return Some(idle);
    }
    if display.await {
        return Some(Duration::ZERO);
    }
    // Input was readable a moment ago. Without it now, try again later.
    Some(input().await.unwrap_or(Duration::ZERO))
}

/// macOS reports nanoseconds since the last input.
pub fn hid_idle(out: &str) -> Option<Duration> {
    let line = out.lines().find(|l| l.contains("\"HIDIdleTime\""))?;
    let value = line.split('=').nth(1)?.trim();
    Some(Duration::from_nanos(value.parse().ok()?))
}

/// Whether an app keeps the display awake, as macOS sums it up for the whole
/// system. Assertions against system sleep are held all the time and say
/// nothing about a person.
pub fn display_held(out: &str) -> bool {
    out.lines()
        .take_while(|line| !line.starts_with("Listed by owning process"))
        .any(|line| {
            let mut words = line.split_whitespace();
            words.next() == Some("PreventUserIdleDisplaySleep")
                && words.next().and_then(|n| n.parse::<u32>().ok()) > Some(0)
        })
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
pub fn open(attempt: Attempt) {
    if !chat_id(&attempt.chat) {
        return;
    }
    let url = format!("claude://code/continue?session={}", attempt.chat);
    let commands = if cfg!(target_os = "macos") {
        first(["open", "/usr/bin/open"], &["-g", &url])
    } else if cfg!(target_os = "linux") {
        first(["xdg-open", "/usr/bin/xdg-open"], &[&url])
    } else {
        return;
    };
    tokio::spawn(async move {
        let mut opened = false;
        for mut command in commands {
            opened = match command.stdout(Stdio::null()).spawn() {
                Ok(mut child) => match timeout(Duration::from_secs(30), child.wait()).await {
                    Ok(Ok(status)) => status.success(),
                    Ok(Err(_)) => false,
                    // Some openers wait for the app. It received the link.
                    Err(_) => true,
                },
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                Err(_) => false,
            };
            break;
        }
        if !opened {
            eprintln!("SuproWire could not open a Claude Desktop chat for its mail.");
            if let Ok(conn) = super::db() {
                let _ = failed(&conn, &attempt);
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
    let Some(attempt) = claim(conn, session, now())? else {
        return Ok(());
    };
    // The chat may have started while the person was checked.
    if !super::claude_cli::occupied(session)? {
        open(attempt);
    }
    Ok(())
}
