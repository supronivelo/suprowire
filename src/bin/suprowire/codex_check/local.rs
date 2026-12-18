//! A queue-only connection. An existing daemon can accept a shared queue item.
//! Otherwise a short-lived stdio app server uses Codex's own durable queue API.
//! This transport never starts a daemon, resumes a thread or starts a turn.
use serde_json::{Value, json};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    time::timeout,
};

const MAX_FRAME: u64 = 4 * 1024 * 1024;
const REQUEST_TIME: Duration = Duration::from_secs(15);

struct Local {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    id: u64,
}

impl Local {
    async fn open(program: &Path) -> Option<Self> {
        let mut child = Command::new(program)
            .args(["app-server", "--stdio"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .ok()?;
        let input = child.stdin.take()?;
        let output = BufReader::new(child.stdout.take()?);
        let mut local = Self {
            child,
            input,
            output,
            id: 0,
        };
        let reply = local
            .exchange(
                "initialize",
                json!({
                    "clientInfo":{"name":"suprowire","version":env!("CARGO_PKG_VERSION")},
                    "capabilities":{"experimentalApi":true}
                }),
            )
            .await?;
        if !reply["result"].is_object() || reply.get("error").is_some() {
            return None;
        }
        local.write(json!({"method":"initialized"})).await?;
        Some(local)
    }

    async fn write(&mut self, message: Value) -> Option<()> {
        let mut line = serde_json::to_vec(&message).ok()?;
        line.push(b'\n');
        self.input.write_all(&line).await.ok()?;
        self.input.flush().await.ok()?;
        Some(())
    }

    async fn exchange(&mut self, method: &str, params: Value) -> Option<Value> {
        self.id += 1;
        self.write(json!({"id":self.id,"method":method,"params":params}))
            .await?;
        for _ in 0..256 {
            let mut line = Vec::new();
            let count = (&mut self.output)
                .take(MAX_FRAME + 1)
                .read_until(b'\n', &mut line)
                .await
                .ok()?;
            if count == 0 || count as u64 > MAX_FRAME || !line.ends_with(b"\n") {
                return None;
            }
            let reply: Value = serde_json::from_slice(&line).ok()?;
            if reply.get("id").is_none() && reply["method"].is_string() {
                if method == "thread/queue/list" && reply["method"] == "thread/queue/changed" {
                    return None;
                }
                continue;
            }
            // This helper has no interactive client. It cannot grant an
            // approval or answer a request from the app server.
            if reply["id"] != self.id || reply.get("method").is_some() {
                return None;
            }
            return Some(reply);
        }
        None
    }

    async fn close(self) {
        let Self {
            mut child,
            input,
            output,
            ..
        } = self;
        drop(input);
        drop(output);
        let _ = timeout(Duration::from_secs(2), child.wait()).await;
    }
}

enum Backend {
    #[cfg(unix)]
    Daemon(super::Rpc),
    Local(Local),
}

pub(crate) struct QueueClient(Backend);

pub(crate) enum QueueAdd {
    Accepted(String),
    Archived,
    Uncertain,
}

impl QueueClient {
    #[cfg(unix)]
    pub(super) fn daemon(rpc: super::Rpc) -> Self {
        Self(Backend::Daemon(rpc))
    }

    pub(crate) async fn open(program: &Path) -> Option<Self> {
        #[cfg(unix)]
        if let Ok(Some(rpc)) =
            timeout(super::PROBE_TIMEOUT, super::Rpc::running(program, true)).await
        {
            return Some(Self::daemon(rpc));
        }
        timeout(REQUEST_TIME, Local::open(program))
            .await
            .ok()?
            .map(|local| Self(Backend::Local(local)))
    }

    async fn exchange(&mut self, method: &str, params: Value) -> Option<Value> {
        timeout(REQUEST_TIME, async {
            match &mut self.0 {
                #[cfg(unix)]
                Backend::Daemon(rpc) => rpc.exchange(method, params).await,
                Backend::Local(local) => local.exchange(method, params).await,
            }
        })
        .await
        .ok()?
    }

    pub(super) async fn request(&mut self, method: &str, params: Value) -> Option<Value> {
        let mut reply = self.exchange(method, params).await?;
        (reply.get("error").is_none() && reply["result"].is_object())
            .then(|| reply["result"].take())
    }

    pub(crate) async fn metadata(&mut self, session: &str) -> Option<Value> {
        let mut data = self
            .request(
                "thread/read",
                json!({"threadId":session,"includeTurns":false}),
            )
            .await?;
        Some(data["thread"].take())
    }

    pub(crate) async fn unarchive(&mut self, session: &str) -> bool {
        self.request("thread/unarchive", json!({"threadId":session}))
            .await
            .is_some_and(|data| {
                data["thread"]["id"] == session
                    && data["thread"]
                        .get("archived")
                        .is_none_or(|value| value == false)
            })
    }

    pub(crate) async fn add(&mut self, session: &str, content: &str) -> QueueAdd {
        let client = uuid::Uuid::new_v4().to_string();
        let input = json!([{"type":"text","text":content,"text_elements":[]}]);
        let Some(reply) = self
            .exchange(
                "thread/queue/add",
                json!({
                    "threadId":session, "input":input,"clientUserMessageId":client,
                    "responsesapiClientMetadata":null
                }),
            )
            .await
        else {
            return QueueAdd::Uncertain;
        };
        let archived = format!(
            "session {session} is archived. Run `codex unarchive {session}` to unarchive it first."
        );
        if reply["error"]["code"] == -32600
            && reply["error"]["message"] == archived
            && reply.get("result").is_none()
        {
            return QueueAdd::Archived;
        }
        let queued = &reply["result"]["queuedSubmission"];
        if reply.get("error").is_none()
            && queued["clientUserMessageId"] == client
            && queued["input"] == input
            && let Some(id) = queued["id"]
                .as_str()
                .filter(|id| suprowire::canonical_id(id))
        {
            return QueueAdd::Accepted(id.to_owned());
        }
        QueueAdd::Uncertain
    }

    pub(crate) async fn close(self) {
        match self.0 {
            #[cfg(unix)]
            Backend::Daemon(mut rpc) => {
                let _ = timeout(Duration::from_secs(2), rpc.socket.close(None)).await;
            }
            Backend::Local(local) => local.close().await,
        }
    }
}
