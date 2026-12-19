//! Wake a sleeping Codex Desktop thread after its mail was queued.
//!
//! Codex Desktop runs its own app server, which SuproWire cannot reach. A
//! queued notice therefore waits until Desktop loads the thread. When no
//! process holds the thread's writer lock, a short-lived stdio app server
//! resumes it, which starts the queued turns. Codex lets only one writer
//! load a thread, and the lock is released only when that process exits, so
//! this helper exits as soon as the queue is empty and the thread is idle.
//! It never approves anything: mail grants no authority.
use serde_json::{Value, json};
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

/// Start a detached helper for a thread that nobody has loaded. Desktop
/// processes its own queue while it holds the thread, so skip it then.
pub(crate) fn spawn(session: &str) {
    if !canonical_id(session)
        || !super::codex_home()
            .is_some_and(|home| crate::activity::codex_writer_free(&home, session))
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
    let lock = crate::receiver::state_dir(None)?.join(format!("codex-wake-{session}.lock"));
    let Some(_turn) = wait_turn(&lock).await? else {
        return Ok(json!({"woken":false,"reason":"waiting"}));
    };
    let free = || {
        super::codex_home().is_some_and(|home| crate::activity::codex_writer_free(&home, session))
    };
    if !free() {
        return Ok(json!({"woken":false,"reason":"loaded"}));
    }
    let mut server = Server::open(&program)
        .await
        .ok_or_else(|| Error::local("codex_unavailable", "Codex did not start."))?;
    let result = server.wake(session, free, || present(&lock)).await;
    server.close().await;
    Ok(json!({"woken":result}))
}

struct Server {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    id: u64,
    /// The turn that is running, from the last turn/started.
    turn: Option<String>,
    /// Whether a turn started since the resume.
    started: bool,
    /// The resume, or the last turn/started or turn/completed.
    changed: Instant,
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
            id: 0,
            turn: None,
            started: false,
            changed: Instant::now(),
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

    async fn read(&mut self) -> Option<Value> {
        let mut line = Vec::new();
        let count = (&mut self.output)
            .take(MAX_FRAME + 1)
            .read_until(b'\n', &mut line)
            .await
            .ok()?;
        if count == 0 || count as u64 > MAX_FRAME || !line.ends_with(b"\n") {
            return None;
        }
        serde_json::from_slice(&line).ok()
    }

    /// Handle one message that is not the reply being waited for.
    async fn handle(&mut self, message: &Value) -> Option<()> {
        let Some(method) = message["method"].as_str() else {
            return Some(());
        };
        if let Some(id) = message.get("id") {
            return self.write(refuse(id, method)).await;
        }
        match method {
            "turn/started" => {
                self.turn = message["params"]["turn"]["id"].as_str().map(str::to_owned);
                self.started = true;
                self.changed = Instant::now();
            }
            "turn/completed" => {
                self.turn = None;
                self.changed = Instant::now();
            }
            _ => {}
        }
        Some(())
    }

    async fn request(&mut self, method: &str, params: Value) -> Option<Value> {
        self.id += 1;
        let id = self.id;
        self.write(json!({"id":id,"method":method,"params":params}))
            .await?;
        timeout(REQUEST_TIME, async {
            loop {
                let message = self.read().await?;
                if message["id"] == id && message.get("method").is_none() {
                    return Some(message);
                }
                self.handle(&message).await?;
            }
        })
        .await
        .ok()?
    }

    async fn queued(&mut self, session: &str) -> Option<usize> {
        let reply = self
            .request("thread/queue/list", json!({"threadId":session}))
            .await?;
        reply["result"]["data"].as_array().map(Vec::len)
    }

    /// No turn is running or about to start. Either Codex reports the thread
    /// idle with nothing queued, or the next turn stalled.
    async fn settled(&mut self, session: &str) -> bool {
        if self.turn.is_some() || self.changed.elapsed() < QUIET {
            return false;
        }
        if self.changed.elapsed() >= STALL {
            return true;
        }
        // Until the first turn starts, an empty queue may only mean that
        // Codex already took the item for it.
        if !self.started {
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
        reply["result"]["thread"]["status"]["type"] == "idle"
            && self.turn.is_none()
            && self.queued(session).await == Some(0)
    }

    /// True once the thread ran its queue. False if there was nothing to do
    /// or another process took the thread first.
    async fn wake(
        &mut self,
        session: &str,
        free: impl Fn() -> bool,
        present: impl Fn() -> bool,
    ) -> bool {
        if self.queued(session).await.is_none_or(|n| n == 0) || !free() {
            return false;
        }
        let Some(reply) = self
            .request("thread/resume", json!({"threadId":session}))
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
            if self.settled(session).await {
                return self.started;
            }
            if !present() {
                break;
            }
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            match timeout(left.min(Duration::from_secs(1)), self.read()).await {
                Ok(Some(message)) => {
                    if self.handle(&message).await.is_none() {
                        return false;
                    }
                }
                Ok(None) => return false,
                Err(_) => {}
            }
        }
        // Return the thread to Desktop. The interrupted turn stays visible there.
        if let Some(turn) = self.turn.clone() {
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
