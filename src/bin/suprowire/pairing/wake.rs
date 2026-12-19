//! Claude Desktop stops a chat's process when it restarts or needs memory,
//! and starts it again only when the chat is opened. A paired chat's monitor
//! records the chat's Desktop ID. While the chat is closed the service holds
//! its mail. It then opens the chat with a `claude://` link, and the chat's
//! own monitor takes the mail. The link also shows the chat in the window.
use rusqlite::{Connection, OptionalExtension, params};
use std::{process::Stdio, time::Duration};
use suprowire::Result;
use tokio::{process::Command, time::timeout};

/// Claude Desktop's own form of a chat ID in its links.
pub fn chat_id(id: &str) -> bool {
    id.strip_prefix("local_").is_some_and(|rest| {
        (1..=64).contains(&rest.len())
            && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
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

/// How long a chat must be closed before the service opens it. A plugin
/// reload restarts the monitor within seconds.
const CLOSED: i64 = 15;
/// Attempts until the chat runs again: at once, then after 2, 4, 8, 16 and
/// 32 minutes.
const TRIES: i64 = 6;

/// The chat to open now: mail waits for it, it has been closed for a while
/// and it was not opened lately. Writes only when that changes.
pub fn due(conn: &Connection, session: &str) -> Result<Option<String>> {
    let row = conn
        .prepare_cached(
            "SELECT chat,closed IS NULL,unixepoch()-coalesce(closed,0),tries,
                    unixepoch()-coalesce(opened,0)
             FROM desktop_chats WHERE session=?1
               AND EXISTS(SELECT 1 FROM waiting_notices WHERE host='claude' AND session=?1)",
        )?
        .query_row([session], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, bool>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })
        .optional()?;
    let Some((chat, open, closed, tries, opened)) = row else {
        return Ok(None);
    };
    if open {
        conn.execute(
            "UPDATE desktop_chats SET closed=unixepoch() WHERE session=? AND closed IS NULL",
            [session],
        )?;
        return Ok(None);
    }
    let wait = if tries == 0 { 0 } else { 60 << tries };
    if closed < CLOSED || tries >= TRIES || opened < wait || !chat_id(&chat) {
        return Ok(None);
    }
    let claimed = conn.execute(
        "UPDATE desktop_chats SET opened=unixepoch(),tries=tries+1 WHERE session=? AND tries=?",
        params![session, tries],
    )?;
    Ok((claimed == 1).then_some(chat))
}

/// Ask Claude Desktop to open the chat, starting the app if needed. Its
/// process starts, and the chat's own monitor delivers the mail.
pub fn open(chat: String) {
    if !chat_id(&chat) {
        return;
    }
    let url = format!("claude://code/continue?session={chat}");
    let mut command = if cfg!(target_os = "macos") {
        // -g keeps the app in the background.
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
        .stderr(Stdio::null());
    tokio::spawn(async move {
        if let Ok(mut child) = command.spawn()
            && timeout(Duration::from_secs(30), child.wait())
                .await
                .is_err()
        {
            let _ = child.kill().await;
        }
    });
}
