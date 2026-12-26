//! Wake a sleeping Codex Desktop thread after its mail was queued.
//!
//! A private app server keeps the writer lock for its whole turn. Prefer
//! opening the queued thread in Desktop itself so Remote can join it live.
//! Both paths first check that the entire queue is unchanged SuproWire mail.
//! Only the private fallback watches turns, refuses approvals and interrupts
//! foreign prompts. Desktop owns its own approvals and user follow-ups.
mod desktop;
use rusqlite::params;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    path::Path,
    process::Stdio,
    time::{Duration, Instant},
};
use suprowire::{Error, Result, canonical_id};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    time::timeout,
};

const MAX_FRAME: u64 = 4 * 1024 * 1024;
const REQUEST_TIME: Duration = Duration::from_secs(60);
/// The longest a woken thread stays away from Desktop.
const MAX_WAKE: Duration = Duration::from_secs(30 * 60);
/// Codex removes a queued item before it reports the turn. A turn that has
/// not started this long after the resume or the last turn never will, for
/// example after a usage limit or an expired login. Desktop runs it later.
const STALL: Duration = Duration::from_secs(60);
/// The next queued turn follows its predecessor within this pause.
const QUIET: Duration = Duration::from_secs(3);
/// A running turn reports its items. One that stays silent this long hangs.
const SILENT_TURN: Duration = Duration::from_secs(10 * 60);
/// Codex reports a turn's user message right after the turn starts. A turn
/// without one this long after its start is not SuproWire's.
const UNCHECKED_TURN: Duration = Duration::from_secs(2);
/// SuproWire forgets its queue items after a week. Desktop runs older ones.
const KEEP: i64 = 7 * 24 * 3600;

// The helper and the receiver need proof of origin before queue/add.
// A private runtime database gives both processes the same proof without
// a disk commit. Losing it disables automatic wake for those older items.
fn submissions() -> Result<rusqlite::Connection> {
    let state = crate::receiver::state_dir(None)?;
    let Some(dir) = crate::receiver::live::ram(&state) else {
        return crate::pairing::db();
    };
    let conn = suprowire::files::database(
        &dir.join("submissions.db"),
        suprowire::files::Database::Private,
    )?;
    conn.execute_batch("PRAGMA trusted_schema=OFF;")?;
    conn.execute_batch(include_str!("../pairing/submissions.sql"))?;
    Ok(conn)
}

/// Remember a queue item before SuproWire adds it to this thread. A
/// running helper may see Codex start it before the queue confirms it.
pub(crate) fn reserve(session: &str, client: &str, content: &str) -> Result<()> {
    let conn = submissions()?;
    conn.execute(
        "DELETE FROM codex_submissions WHERE created<unixepoch()-?",
        [KEEP],
    )?;
    conn.execute(
        "INSERT INTO codex_submissions(session,client,digest) VALUES(?,?,?)",
        params![
            session,
            client,
            Sha256::digest(content.as_bytes()).as_slice()
        ],
    )?;
    Ok(())
}

/// The queue accepted a reserved item under this submission ID.
pub(crate) fn accepted(session: &str, client: &str, submission: &str) {
    match submissions().and_then(|conn| {
        Ok(conn.execute(
            "UPDATE codex_submissions SET submission=? WHERE session=? AND client=?",
            params![submission, session, client],
        )?)
    }) {
        // The reservation still identifies the item by its client ID and text.
        Ok(1) => {}
        Ok(_) => eprintln!("SuproWire found no record of Codex queue item {client}"),
        Err(e) => eprintln!("SuproWire could not record the Codex queue item: {e}"),
    }
}

/// The recorded submission ID, if known, and digest of a SuproWire item.
fn recorded(session: &str, client: &str) -> Option<(Option<String>, Vec<u8>)> {
    let find = |conn: rusqlite::Connection| {
        conn.query_row(
            "SELECT submission,digest FROM codex_submissions WHERE session=? AND client=?",
            params![session, client],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok()
    };
    // Items from an older receiver may still be in the queue.
    find(submissions().ok()?).or_else(|| find(crate::pairing::db().ok()?))
}

/// A queued item exactly as SuproWire added it. An edit that keeps the ID
/// and text but changes anything else is not SuproWire's.
fn ours(session: &str, item: &Value) -> bool {
    let (Some(id), Some(client)) = (item["id"].as_str(), item["clientUserMessageId"].as_str())
    else {
        return false;
    };
    canonical_id(client)
        && recorded(session, client).is_some_and(|(submission, digest)| {
            submission.is_none_or(|known| known == id) && super::queue::original(item, id, &digest)
        })
}

fn verified_queue(session: &str, result: &Value) -> Option<usize> {
    if result.get("threadId").is_some_and(|id| id != session) || !result["nextCursor"].is_null() {
        return None;
    }
    let items = result["data"].as_array()?;
    items
        .iter()
        .all(|item| ours(session, item))
        .then_some(items.len())
}

/// The user message that started a turn, if SuproWire added it.
fn our_message(session: &str, item: &Value) -> bool {
    let text = match item["content"].as_array().map(Vec::as_slice) {
        Some([input])
            if input == &json!({"type":"text","text":input["text"],"text_elements":[]}) =>
        {
            input["text"].as_str()
        }
        _ => None,
    };
    item["type"] == "userMessage"
        && text
            .zip(item["clientId"].as_str())
            .is_some_and(|(text, client)| {
                canonical_id(client)
                    && recorded(session, client).is_some_and(|(_, digest)| {
                        digest == Sha256::digest(text.as_bytes()).as_slice()
                    })
            })
}

fn lock_path(session: &str) -> Result<std::path::PathBuf> {
    Ok(crate::receiver::state_dir(None)?.join(format!("codex-wake-{session}.lock")))
}

/// A helper holds the thread and may already have checked its queue.
fn helper_running(session: &str) -> bool {
    lock_path(session)
        .and_then(|path| suprowire::files::receiver_file(&path))
        .is_ok_and(|file| file.try_lock().is_err())
}

/// Start a detached helper for a thread that nobody has loaded. Desktop
/// processes its own queue while it holds the thread, so skip it then. A
/// helper that holds the thread may be about to leave: queue another.
pub(crate) fn spawn(session: &str) {
    if !canonical_id(session)
        || !(super::codex_home()
            .is_some_and(|home| crate::activity::codex_writer_free(&home, session))
            || helper_running(session))
    {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    // The helper outlives a short CLI call that queued the notice. Tokio
    // reaps it in the background once it exits.
    if let Err(e) = Command::new(exe)
        .args(["internal", "wake-codex", "--thread", session])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .process_group(0)
        .spawn()
    {
        eprintln!("SuproWire could not wake the Codex thread: {e}");
    }
}

/// Serialize helpers per thread. A later helper starts after the earlier
/// one exits, and finds any notice queued in the meantime. One helper waits
/// at most: it covers every notice queued while it waits.
async fn wait_turn(path: &Path) -> Result<Option<std::fs::File>> {
    let file = suprowire::files::receiver_file(path)?;
    if file.try_lock().is_ok() {
        return Ok(Some(file));
    }
    let next = suprowire::files::receiver_file(&path.with_extension("next"))?;
    if next.try_lock().is_err() {
        return Ok(None);
    }
    let start = Instant::now();
    while file.try_lock().is_err() {
        if !present(path) {
            return Ok(None);
        }
        if start.elapsed() > MAX_WAKE + Duration::from_secs(120) {
            return Err(Error::local("in_use", "Another wake-up holds this thread."));
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    Ok(Some(file))
}

/// The lock disappears with SuproWire's state, for example on uninstall.
/// A helper then has nothing left to deliver for.
fn present(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

pub(crate) async fn run(session: &str) -> Result<Value> {
    if !canonical_id(session) {
        return Err(Error::invalid("thread"));
    }
    let program = crate::receiver::codex_path()?;
    let lock = lock_path(session)?;
    let Some(_turn) = wait_turn(&lock).await? else {
        return Ok(json!({"woken":false,"reason":"waiting"}));
    };
    let free = || {
        super::codex_home().is_some_and(|home| crate::activity::codex_writer_free(&home, session))
    };
    if !free() {
        return Ok(json!({"woken":false,"reason":"loaded"}));
    }
    if let Some(mut opener) = desktop::opener(session) {
        // A queue-only client can inspect the durable queue without ever
        // subscribing to the thread or taking the writer lock.
        let mut client = super::QueueClient::open(&program).await.ok_or_else(|| {
            Error::local("codex_unavailable", "Could not inspect the Codex queue.")
        })?;
        let queue = client
            .request("thread/queue/list", json!({"threadId":session}))
            .await;
        let ready = queue
            .as_ref()
            .and_then(|v| verified_queue(session, v))
            .is_some_and(|n| n > 0);
        let launched = if ready && present(&lock) && free() {
            opener.spawn().ok()
        } else {
            client.close().await;
            return Ok(json!({"woken":false}));
        };
        client.close().await;
        if let Some(child) = launched
            && desktop::claimed(child, free, || present(&lock)).await
        {
            return Ok(json!({"woken":true}));
        }
        // A link may have been accepted without ever loading this thread.
        // Recheck the writer and the complete queue before any resume.
        if !present(&lock) || !free() {
            return Ok(json!({"woken":false}));
        }
    }
    let mut server = Server::open(&program)
        .await
        .ok_or_else(|| Error::local("codex_unavailable", "Codex did not start."))?;
    server.session = session.to_owned();
    let result = server.wake(session, free, || present(&lock)).await;
    server.close().await;
    Ok(json!({"woken":result}))
}

struct Server {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    /// A frame that a timeout interrupted. The next read continues it.
    pending: Vec<u8>,
    id: u64,
    session: String,
    /// The turn that is running, from the last turn/started.
    turn: Option<String>,
    /// A started turn whose user message is not yet checked.
    unchecked: Option<(String, Instant)>,
    /// Codex started a turn that SuproWire did not add. The helper
    /// interrupted it and returns the thread to Desktop.
    foreign: bool,
    /// The request ID and turn of the interrupt, and whether Codex answered.
    interrupt: Option<(u64, String, bool)>,
    /// Whether a turn started since the resume.
    started: bool,
    /// The resume, or the last turn/started or turn/completed.
    changed: Instant,
    /// Counts turn/started and turn/completed, so a check that awaits a
    /// reply sees a turn that started or ended meanwhile.
    events: u64,
    /// The last message from the app server.
    heard: Instant,
}

impl Server {
    async fn open(program: &Path) -> Option<Self> {
        // Desktop keeps its threads in this home. A Codex wrapper on PATH may
        // otherwise select another account's home.
        let home = super::codex_home()?;
        let mut child = Command::new(program)
            .args(["app-server", "--stdio"])
            .env("CODEX_HOME", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .ok()?;
        let input = child.stdin.take()?;
        let output = BufReader::new(child.stdout.take()?);
        let mut server = Self {
            child,
            input,
            output,
            pending: Vec::new(),
            id: 0,
            session: String::new(),
            turn: None,
            unchecked: None,
            foreign: false,
            interrupt: None,
            started: false,
            changed: Instant::now(),
            events: 0,
            heard: Instant::now(),
        };
        server
            .request(
                "initialize",
                json!({
                    "clientInfo":{"name":"suprowire","version":env!("CARGO_PKG_VERSION")},
                    "capabilities":{"experimentalApi":true}
                }),
            )
            .await?;
        server.write(json!({"method":"initialized"})).await?;
        Some(server)
    }

    async fn write(&mut self, message: Value) -> Option<()> {
        let mut line = serde_json::to_vec(&message).ok()?;
        line.push(b'\n');
        self.input.write_all(&line).await.ok()?;
        self.input.flush().await.ok()?;
        Some(())
    }

    // Cancel-safe: read_until appends what it consumed to self.pending.
    async fn read(&mut self) -> Option<Value> {
        let limit = (MAX_FRAME + 1).saturating_sub(self.pending.len() as u64);
        (&mut self.output)
            .take(limit)
            .read_until(b'\n', &mut self.pending)
            .await
            .ok()?;
        if self.pending.len() as u64 > MAX_FRAME || !self.pending.ends_with(b"\n") {
            return None;
        }
        self.heard = Instant::now();
        serde_json::from_slice(&std::mem::take(&mut self.pending)).ok()
    }

    /// Handle one message that is not the reply being waited for.
    async fn handle(&mut self, message: &Value) -> Option<()> {
        let Some(method) = message["method"].as_str() else {
            if let Some((id, _, answered)) = &mut self.interrupt
                && message["id"] == *id
            {
                *answered = true;
            }
            return Some(());
        };
        if let Some(id) = message.get("id") {
            return self.write(refuse(id, method)).await;
        }
        let params = &message["params"];
        match method {
            "turn/started" => {
                self.turn = params["turn"]["id"].as_str().map(str::to_owned);
                self.unchecked = self.turn.clone().map(|turn| (turn, Instant::now()));
                self.started = true;
                self.changed = Instant::now();
                self.events += 1;
            }
            "item/started" | "item/completed" if params["item"]["type"] == "userMessage" => {
                if let Some((turn, _)) = &self.unchecked
                    && params["turnId"].as_str().is_none_or(|id| id == turn)
                {
                    if our_message(&self.session, &params["item"]) {
                        self.unchecked = None;
                    } else {
                        return self.stop().await;
                    }
                }
            }
            "turn/completed" => {
                self.turn = None;
                self.unchecked = None;
                self.changed = Instant::now();
                self.events += 1;
            }
            _ => {}
        }
        Some(())
    }

    /// Interrupt a turn that SuproWire did not add, once, without waiting
    /// for the reply. Codex starts no further queued item after an
    /// interrupted turn. The helper waits for the reply before it leaves.
    async fn stop(&mut self) -> Option<()> {
        self.foreign = true;
        let Some((turn, _)) = self.unchecked.take() else {
            return Some(());
        };
        if self.interrupt.is_some() {
            return Some(());
        }
        self.id += 1;
        self.interrupt = Some((self.id, turn.clone(), false));
        let params = json!({"threadId":self.session,"turnId":turn});
        self.write(json!({"id":self.id,"method":"turn/interrupt","params":params}))
            .await
    }

    /// The time left before an unchecked turn counts as foreign.
    fn unchecked_left(&self) -> Option<Duration> {
        self.unchecked
            .as_ref()
            .map(|(_, started)| UNCHECKED_TURN.saturating_sub(started.elapsed()))
    }

    /// Read and handle one message within `wait`, or None once the app
    /// server is gone. An unchecked turn that runs out of time meanwhile is
    /// interrupted, also while a request waits for its reply.
    async fn next(&mut self, wait: Duration) -> Option<Option<Value>> {
        let wait = self.unchecked_left().map_or(wait, |left| wait.min(left));
        match timeout(wait, self.read()).await {
            Ok(Some(message)) => {
                self.handle(&message).await?;
                Some(Some(message))
            }
            Ok(None) => None,
            Err(_) => {
                if self.unchecked_left() == Some(Duration::ZERO) {
                    self.stop().await?;
                }
                Some(None)
            }
        }
    }

    async fn request(&mut self, method: &str, params: Value) -> Option<Value> {
        self.id += 1;
        let id = self.id;
        self.write(json!({"id":id,"method":method,"params":params}))
            .await?;
        let deadline = Instant::now() + REQUEST_TIME;
        loop {
            let left = deadline.checked_duration_since(Instant::now())?;
            if let Some(message) = self.next(left).await?
                && message["id"] == id
                && message.get("method").is_none()
            {
                return Some(message);
            }
        }
    }

    async fn queued(&mut self, session: &str) -> Option<usize> {
        let reply = self
            .request("thread/queue/list", json!({"threadId":session}))
            .await?;
        reply["result"]["data"].as_array().map(Vec::len)
    }

    /// The number of queued items, if SuproWire added every one. A prompt
    /// the user queued, or one that SuproWire no longer knows, runs only
    /// when Desktop opens the thread.
    async fn only_ours(&mut self, session: &str) -> Option<usize> {
        let reply = self
            .request("thread/queue/list", json!({"threadId":session}))
            .await?;
        if reply.get("error").is_some() {
            return None;
        }
        verified_queue(session, &reply["result"])
    }

    /// No turn is running or about to start. Either Codex reports the thread
    /// idle with nothing queued, or the next turn stalled.
    async fn settled(&mut self, session: &str) -> bool {
        if self.foreign {
            return true;
        }
        if self.unchecked_left() == Some(Duration::ZERO) {
            let _ = self.stop().await;
            return true;
        }
        if self.turn.is_some() {
            return self.heard.elapsed() >= SILENT_TURN;
        }
        if self.changed.elapsed() < QUIET {
            return false;
        }
        if self.changed.elapsed() >= STALL {
            return true;
        }
        // Codex can start the next item while a request below waits for its
        // reply. Such a turn runs to its end unless it is foreign, so each
        // answer counts only if no turn started or ended meanwhile.
        let events = self.events;
        let calm = |server: &Self| server.events == events && server.turn.is_none();
        // Leave before the next item starts if it is not SuproWire's.
        if self.only_ours(session).await.is_none() {
            return self.foreign || calm(self);
        }
        // Until the first turn starts, an empty queue may only mean that
        // Codex already took the item for it.
        if !self.started || !calm(self) {
            return false;
        }
        let Some(reply) = self
            .request(
                "thread/read",
                json!({"threadId":session,"includeTurns":false}),
            )
            .await
        else {
            return false;
        };
        if reply["result"]["thread"]["status"]["type"] != "idle" || !calm(self) {
            return false;
        }
        self.queued(session).await == Some(0) && calm(self)
    }

    /// True once the thread ran its queue. False if there was nothing to do
    /// or another process took the thread first.
    async fn wake(
        &mut self,
        session: &str,
        free: impl Fn() -> bool,
        present: impl Fn() -> bool,
    ) -> bool {
        if self.only_ours(session).await.is_none_or(|n| n == 0) || !present() || !free() {
            return false;
        }
        // The queued turn can start before we finish reading the reply.
        // Fetching the entire history may exceed MAX_FRAME and close the
        // app server mid-turn. We only need the thread ID and live events.
        let Some(reply) = self
            .request(
                "thread/resume",
                json!({"threadId":session,"excludeTurns":true}),
            )
            .await
        else {
            return false;
        };
        // Codex refuses a second writer. Desktop then runs its own queue.
        if reply.get("error").is_some() || reply["result"]["thread"]["id"] != session {
            return false;
        }
        self.changed = Instant::now();
        let deadline = self.changed + MAX_WAKE;
        loop {
            if self.settled(session).await || !present() {
                break;
            }
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            if self.next(left.min(Duration::from_secs(1))).await.is_none() {
                return false;
            }
        }
        // Return the thread to Desktop. The interrupted turn stays visible there.
        let deadline = Instant::now() + REQUEST_TIME;
        while let Some((_, _, false)) = self.interrupt {
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            if self.next(left).await.is_none() {
                break;
            }
        }
        if let Some(turn) = self.turn.clone()
            && self
                .interrupt
                .as_ref()
                .is_none_or(|(_, stopped, _)| *stopped != turn)
        {
            let _ = self
                .request("turn/interrupt", json!({"threadId":session,"turnId":turn}))
                .await;
        }
        self.started
    }

    /// Exiting the app server releases the writer lock.
    async fn close(self) {
        let Self {
            mut child,
            input,
            output,
            ..
        } = self;
        drop(input);
        drop(output);
        if timeout(Duration::from_secs(10), child.wait())
            .await
            .is_err()
        {
            let _ = child.kill().await;
        }
    }
}

/// No one is present to approve. Decline everything a turn may ask for.
fn refuse(id: &Value, method: &str) -> Value {
    let result = match method {
        "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
            json!({"decision":"decline"})
        }
        "execCommandApproval" | "applyPatchApproval" => json!({"decision":"denied"}),
        "mcpServer/elicitation/request" => json!({"action":"decline","content":null}),
        _ => {
            return json!({"id":id,"error":{"code":-32601,
                "message":"SuproWire woke this thread for mail and cannot answer this request."}});
        }
    };
    json!({"id":id,"result":result})
}

#[test]
fn a_woken_thread_declines_every_approval() {
    let id = json!(7);
    for (method, result) in [
        (
            "item/commandExecution/requestApproval",
            json!({"decision":"decline"}),
        ),
        (
            "item/fileChange/requestApproval",
            json!({"decision":"decline"}),
        ),
        ("execCommandApproval", json!({"decision":"denied"})),
        ("applyPatchApproval", json!({"decision":"denied"})),
        (
            "mcpServer/elicitation/request",
            json!({"action":"decline","content":null}),
        ),
    ] {
        assert_eq!(refuse(&id, method), json!({"id":7,"result":result}));
    }
    for method in [
        "item/permissions/requestApproval",
        "item/tool/requestUserInput",
        "item/tool/call",
        "account/chatgptAuthTokens/refresh",
    ] {
        let reply = refuse(&id, method);
        assert_eq!(reply["error"]["code"], -32601);
        assert!(reply.get("result").is_none());
    }
}
