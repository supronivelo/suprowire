//! Codex daemon access. Probes only read thread metadata. Only delivery may
//! unarchive a thread, and cleanup requires a verified queue submission ID.
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{process::Command, time::timeout};

mod local;
mod primary;
mod queue;
#[cfg(unix)]
pub(crate) mod wake;
pub(crate) use local::{QueueAdd, QueueClient};
pub(crate) use primary::{may_resume, observe_frontend};
pub use queue::remove_notice;
#[cfg(unix)]
use {
    futures_util::{SinkExt, StreamExt},
    serde_json::{Value, json},
    tokio::net::UnixStream,
    tokio_tungstenite::{
        WebSocketStream, client_async_with_config,
        tungstenite::{Message, protocol::WebSocketConfig},
    },
};

const PROBE_TIMEOUT: Duration = Duration::from_millis(1800);
const SHARED_PROBE_TIMEOUT: Duration = Duration::from_secs(15);

type Activity = (&'static str, &'static str);
type ActivityMap = std::collections::HashMap<String, Activity>;

/// One read-only daemon discovery and one connection for the entire local
/// snapshot. No daemon start, thread resume, queue or transcript inspection.
/// Preserve usable replies if another session stalls past the shared deadline.
pub(crate) async fn probe_activity(sessions: &[String]) -> ActivityMap {
    let mut result = ActivityMap::new();
    #[cfg(unix)]
    let mut unique = Vec::new();
    // Bound input even if a future caller supplies duplicate or invalid IDs.
    for session in sessions.iter().take(512) {
        if session.len() != 36 || !suprowire::canonical_id(session) || result.contains_key(session)
        {
            continue;
        }
        result.insert(session.clone(), ("unknown", "host_unavailable"));
        #[cfg(unix)]
        unique.push(session.as_str());
    }
    #[cfg(unix)]
    if !unique.is_empty() {
        let _ = timeout(Duration::from_secs(1), async {
            // A desktop refresh must not launch a CLI or start a daemon.
            let path = control_socket()?;
            read_activity(path.to_str()?, &unique, &mut result).await
        })
        .await;
    }
    result
}

#[cfg(unix)]
fn control_socket() -> Option<std::path::PathBuf> {
    use std::os::unix::fs::FileTypeExt;
    let path = codex_home()?.join("app-server-control/app-server-control.sock");
    let info = path.metadata().ok()?;
    (info.file_type().is_socket() && suprowire::files::private(&info)).then_some(path)
}

pub(super) fn codex_home() -> Option<std::path::PathBuf> {
    std::env::var_os("CODEX_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::home_dir().map(|p| p.join(".codex")))
        .filter(|p| p.is_absolute())
}

// thread/read includes a preview even with includeTurns=false. Deserialize
// only the metadata required for the local indicator. Never retain the
// preview, paths, or any message text in the result.
#[cfg(unix)]
#[derive(serde::Deserialize)]
struct ActivityReply {
    id: u64,
    result: Option<ActivityResult>,
    error: Option<ActivityError>,
}
#[cfg(unix)]
#[derive(serde::Deserialize)]
struct ActivityError {
    code: i64,
    message: String,
}
#[cfg(unix)]
#[derive(serde::Deserialize)]
struct ActivityResult {
    thread: ActivityThread,
}
#[cfg(unix)]
#[derive(serde::Deserialize)]
struct ActivityThread {
    id: String,
    archived: Option<bool>,
    status: Option<Value>,
}

#[cfg(unix)]
impl ActivityReply {
    fn state(self, session: &str) -> Activity {
        const UNKNOWN: Activity = ("unknown", "unknown");
        if let Some(error) = self.error {
            // The desktop host can own a thread that the daemon has not
            // loaded. Lack of telemetry alone is never evidence of a fault.
            return if self.result.is_none()
                && error.code == -32600
                && error.message.strip_prefix("thread not loaded: ") == Some(session)
            {
                ("unknown", "not_loaded")
            } else {
                UNKNOWN
            };
        }
        let Some(result) = self.result else {
            return UNKNOWN;
        };
        let thread = result.thread;
        if thread.id != session {
            return UNKNOWN;
        }
        if thread.archived == Some(true) {
            return ("problem", "thread_unavailable");
        }
        let Some(status) = thread.status else {
            return UNKNOWN;
        };
        match status["type"].as_str() {
            Some("active") => match status["activeFlags"].as_array() {
                Some(flags) if flags.iter().any(|f| f == "waitingOnApproval") => {
                    ("waiting", "approval")
                }
                Some(flags) if flags.iter().any(|f| f == "waitingOnUserInput") => {
                    ("waiting", "input")
                }
                Some(flags) if flags.is_empty() => ("working", "unknown"),
                _ => UNKNOWN,
            },
            Some("idle") => ("idle", "unknown"),
            Some("notLoaded") => ("unknown", "not_loaded"),
            Some("systemError") => ("problem", "model_error"),
            _ => UNKNOWN,
        }
    }
}

#[cfg(unix)]
async fn read_activity(path: &str, sessions: &[&str], out: &mut ActivityMap) -> Option<()> {
    let mut rpc = Rpc::open(path, false).await?;
    if rpc.socket.get_ref().peer_cred().ok()?.uid() != rustix::process::getuid().as_raw() {
        return None;
    }
    // A small pipeline supports out-of-order replies without opening a
    // connection per session. A stalled request need not block the rest.
    let mut pending = std::collections::HashMap::new();
    let mut remaining = sessions.iter().copied();
    for _ in 0..(sessions.len() * 2 + 32) {
        while pending.len() < 8 {
            let Some(session) = remaining.next() else {
                break;
            };
            rpc.id += 1;
            let request = json!({"id":rpc.id,"method":"thread/read","params":{"threadId":session,"includeTurns":false}});
            rpc.socket
                .send(Message::text(request.to_string()))
                .await
                .ok()?;
            pending.insert(rpc.id, session);
        }
        if pending.is_empty() {
            break;
        }
        let Message::Text(frame) = rpc.socket.next().await?.ok()? else {
            continue;
        };
        let Ok(reply) = serde_json::from_str::<ActivityReply>(&frame) else {
            continue;
        };
        let Some(session) = pending.remove(&reply.id) else {
            continue;
        };
        out.insert(session.to_owned(), reply.state(session));
    }
    let _ = rpc.socket.close(None).await;
    Some(())
}

pub async fn check(program: &Path, session: &str) -> &'static str {
    let terminal = may_resume(session);
    // The shared path can need a cold stdio app-server start. Give its
    // metadata-only verification a separate budget from a daemon probe.
    let budget = if terminal {
        PROBE_TIMEOUT
    } else {
        SHARED_PROBE_TIMEOUT
    };
    timeout(budget, probe(program, session, terminal))
        .await
        .ok()
        .flatten()
        .unwrap_or("unverified")
}

async fn inspect(program: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .ok()?;
    output.status.success().then_some(output.stdout)
}

async fn probe(program: &Path, session: &str, terminal: bool) -> Option<&'static str> {
    let help = inspect(program, &["queue", "--help"]).await?;
    let help = std::str::from_utf8(&help).ok()?;
    if !["--thread", "--message", "--resume"]
        .iter()
        .all(|arg| help.contains(arg))
    {
        return Some("queue_unavailable");
    }
    #[cfg(unix)]
    {
        if !help.contains("--remote") {
            return Some("queue_unavailable");
        }
    }
    if terminal {
        #[cfg(unix)]
        {
            let info = daemon(program).await?;
            if info["status"] != "running" {
                return Some("daemon_unavailable");
            }
            return thread(info["socketPath"].as_str()?, session).await;
        }
        #[cfg(not(unix))]
        return None;
    }
    // A Desktop or other externally owned thread uses the shared queue.
    // Verify its metadata through a queue-only connection, without starting
    // the CLI daemon or loading the selected thread.
    let mut client = QueueClient::open(program).await?;
    let info = client.metadata(session).await;
    client.close().await;
    info.map(|info| {
        if info["id"] == session && info["archived"] != true {
            "queue_ready"
        } else {
            "thread_unverified"
        }
    })
}

// A daemon started by the Linux receiver must outlive a service restart.
// Only move the bootstrap command to a transient user scope. The service
// still owns its probes, queue submissions, and other short-lived children.
#[cfg(unix)]
pub(crate) fn daemon_command(program: &Path, action: &str) -> (Command, bool) {
    #[cfg(target_os = "linux")]
    if action == "start" {
        let runner = Path::new("/usr/bin/systemd-run");
        // A missing runner must fail like any other scope error. Falling
        // back here would tie Codex to the receiver's next shutdown.
        if let Ok(groups) = std::fs::read_to_string("/proc/self/cgroup")
            && let Some(scoped) = scoped_start(program, runner, &groups)
        {
            return (scoped, true);
        }
    }
    let mut command = Command::new(program);
    command.args(["app-server", "daemon", action]);
    (command, false)
}

#[cfg(target_os = "linux")]
fn in_receiver_service(groups: &str) -> bool {
    groups.lines().any(|line| {
        let mut fields = line.splitn(3, ':');
        fields.next();
        matches!(fields.next(), Some("" | "name=systemd"))
            && fields
                .next()
                .is_some_and(|path| path.split('/').any(|unit| unit == "suprowire.service"))
    })
}

#[cfg(target_os = "linux")]
fn scoped_start(program: &Path, runner: &Path, groups: &str) -> Option<Command> {
    if !in_receiver_service(groups) {
        return None;
    }
    let mut command = Command::new(runner);
    command.args(["--user", "--scope", "--quiet", "--no-ask-password"]);
    // Recent systemd-run versions expand variables even in scope mode.
    // Older versions lack this switch. Only require it for a literal '$'.
    if program.as_os_str().as_encoded_bytes().contains(&b'$') {
        command.arg("--expand-environment=no");
    }
    command
        .arg("--")
        .arg(program)
        .args(["app-server", "daemon", "start"]);
    Some(command)
}

#[cfg(unix)]
async fn daemon(program: &Path) -> Option<Value> {
    let data = inspect(program, &["app-server", "daemon", "version"]).await?;
    serde_json::from_slice(&data).ok()
}

#[cfg(unix)]
struct Rpc {
    socket: WebSocketStream<UnixStream>,
    id: u64,
}

#[cfg(unix)]
impl Rpc {
    async fn running(program: &Path, experimental: bool) -> Option<Self> {
        let info = daemon(program).await?;
        if info["status"] != "running" {
            return None;
        }
        Self::open(info["socketPath"].as_str()?, experimental).await
    }

    async fn open(path: &str, experimental: bool) -> Option<Self> {
        if !Path::new(path).is_absolute() {
            return None;
        }
        let stream = UnixStream::connect(path).await.ok()?;
        let config = WebSocketConfig::default().max_message_size(Some(4 * 1024 * 1024));
        let (socket, _) = client_async_with_config("ws://localhost/", stream, Some(config))
            .await
            .ok()?;
        let mut rpc = Self { socket, id: 0 };
        let mut params = json!({"clientInfo":{
            "name":"suprowire","version":env!("CARGO_PKG_VERSION")}});
        if experimental {
            params["capabilities"] = json!({"experimentalApi":true});
        }
        rpc.request("initialize", params).await?;
        rpc.socket
            .send(Message::text(r#"{"method":"initialized"}"#))
            .await
            .ok()?;
        Some(rpc)
    }

    async fn exchange(&mut self, method: &str, params: Value) -> Option<Value> {
        self.id += 1;
        let req = json!({"method":method,"id":self.id,"params":params});
        self.socket
            .send(Message::text(req.to_string()))
            .await
            .ok()?;
        while let Some(Ok(frame)) = self.socket.next().await {
            let Message::Text(text) = frame else { continue };
            let reply: Value = serde_json::from_str(&text).ok()?;
            if reply.get("id").is_none() && reply["method"].is_string() {
                // Discard a scan if Codex reports a concurrent queue mutation.
                if reply["method"] == "thread/queue/changed" && method == "thread/queue/list" {
                    return None;
                }
                continue;
            }
            if reply["id"] != self.id || reply.get("method").is_some() {
                return None;
            }
            return Some(reply);
        }
        None
    }

    async fn request(&mut self, method: &str, params: Value) -> Option<Value> {
        let mut reply = self.exchange(method, params).await?;
        (reply.get("error").is_none() && reply["result"].is_object())
            .then(|| reply["result"].take())
    }

    async fn metadata(&mut self, session: &str) -> Option<Value> {
        let mut reply = self
            .request(
                "thread/read",
                json!({"threadId":session,"includeTurns":false}),
            )
            .await?;
        let _ = self.socket.close(None).await;
        Some(reply["thread"].take())
    }
}

#[cfg(unix)]
async fn thread(path: &str, session: &str) -> Option<&'static str> {
    let info = Rpc::open(path, false).await?.metadata(session).await?;
    Some(if info["id"] == session && info["archived"] != true {
        "queue_ready"
    } else {
        "thread_unverified"
    })
}

/// A thread ID is not a display name. Use the same local daemon as queue,
/// and require an answer for this exact ID before making another submission.
#[cfg(unix)]
pub async fn unarchive(program: &Path, session: &str) -> bool {
    if !suprowire::canonical_id(session) {
        return false;
    }
    let result = timeout(Duration::from_secs(15), async {
        Rpc::running(program, false)
            .await?
            .request("thread/unarchive", json!({"threadId":session}))
            .await
    })
    .await;
    matches!(result, Ok(Some(data)) if data["thread"]["id"] == session
        && data["thread"].get("archived").is_none_or(|value| value == false))
}

/// Never resume a thread to detect an active turn. Unknown status is not idle.
#[cfg(unix)]
pub async fn active(program: &Path, session: &str) -> Option<bool> {
    if !suprowire::canonical_id(session) {
        return None;
    }
    timeout(PROBE_TIMEOUT, async {
        let info = Rpc::running(program, false)
            .await?
            .metadata(session)
            .await?;
        if info["status"]["type"] == "notLoaded" {
            return None;
        }
        activity(info, session)
    })
    .await
    .ok()
    .flatten()
    .or_else(|| crate::activity::codex_writer_busy(session))
}

#[cfg(unix)]
fn activity(info: Value, session: &str) -> Option<bool> {
    if info["id"] != session || info.get("archived").is_some_and(|v| v != false) {
        return None;
    }
    match info["status"]["type"].as_str()? {
        "active" => Some(true),
        "idle" | "notLoaded" => Some(false),
        _ => None,
    }
}

#[cfg(not(unix))]
pub async fn active(_: &Path, session: &str) -> Option<bool> {
    crate::activity::codex_writer_busy(session)
}

#[cfg(all(test, unix))]
mod tests {
    use futures_util::{SinkExt, StreamExt};
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::path::Path;
    use tokio_tungstenite::{accept_async, tungstenite::Message};

    const THREAD: &str = "01991022-6666-7555-8888-222222222222";
    const NOTICE: &str = "01991022-6666-7555-8888-333333333333";
    const USER: &str = "01991022-6666-7555-8888-444444444444";
    const TEXT: &str = "lab/test/claude · SuproWire  #000062";
    type Step = (&'static str, Value, Value);

    #[cfg(target_os = "linux")]
    #[test]
    fn only_a_service_daemon_start_uses_a_separate_user_scope() {
        let program = Path::new("/home/test/$bin dir/codex");
        let runner = Path::new("/usr/bin/systemd-run");
        let (probe, scoped) = super::daemon_command(program, "version");
        assert!(!scoped);
        assert_eq!(probe.as_std().get_program(), program);
        assert!(
            probe
                .as_std()
                .get_args()
                .eq(["app-server", "daemon", "version"])
        );
        for groups in [
            "0::/user.slice/user@1000.service/app.slice/suprowire.service\n",
            "4:cpu:/user\n1:name=systemd:/user/suprowire.service/sub",
        ] {
            let cmd = super::scoped_start(program, runner, groups).unwrap();
            assert_eq!(cmd.as_std().get_program(), runner);
            assert!(cmd.as_std().get_args().eq([
                "--user",
                "--scope",
                "--quiet",
                "--no-ask-password",
                "--expand-environment=no",
                "--",
                program.to_str().unwrap(),
                "app-server",
                "daemon",
                "start",
            ]));
        }
        for groups in [
            "0::/user.slice/other-suprowire.service",
            "0::/user.slice/suprowire.service.scope",
            "4:cpu:/user/suprowire.service",
            "",
        ] {
            assert!(super::scoped_start(program, runner, groups).is_none());
        }
    }

    fn item(id: &str) -> Value {
        json!({"id":id,"clientUserMessageId":"01991022-6666-7555-8888-555555555555",
            "input":[{"type":"text","text":TEXT,"text_elements":[]}],
            "responsesapiClientMetadata":null})
    }

    fn list(cursor: Option<&str>, items: Vec<Value>, next: Option<&str>) -> Step {
        (
            "thread/queue/list",
            json!({"threadId":THREAD,"cursor":cursor}),
            json!({"data":items,"nextCursor":next}),
        )
    }

    // The control socket is private to this test.
    // Unexpected calls (including a delete after a failed check) fail the test.
    async fn exchange(steps: Vec<Step>) -> Option<bool> {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("control");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        let queue = steps[0].0 != "thread/read";
        let client = async {
            let mut rpc = super::Rpc::open(socket.to_str().unwrap(), queue)
                .await
                .unwrap();
            if queue {
                let mut client = super::QueueClient::daemon(rpc);
                let result =
                    super::queue::remove(&mut client, THREAD, NOTICE, &Sha256::digest(TEXT)).await;
                client.close().await;
                result
            } else {
                super::activity(rpc.metadata(THREAD).await?, THREAD)
            }
        };
        let server = async {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = accept_async(stream).await.unwrap();
            let mut init = json!({"clientInfo":{
                "name":"suprowire","version":env!("CARGO_PKG_VERSION")}});
            if queue {
                init["capabilities"] = json!({"experimentalApi":true});
            }
            let setup = [
                ("initialize", init, json!({})),
                ("initialized", Value::Null, Value::Null),
            ];
            for (method, params, result) in setup.into_iter().chain(steps) {
                let frame = socket.next().await.unwrap().unwrap();
                let req: Value = serde_json::from_str(frame.to_text().unwrap()).unwrap();
                assert_eq!(req["method"], method);
                assert_eq!(req["params"], params);
                if method == "initialized" {
                    continue;
                }
                let reply = if result.get("method").is_some() {
                    result
                } else if result.get("error").is_some() {
                    json!({"id":req["id"],"error":result["error"]})
                } else {
                    json!({"id":req["id"],"result":result})
                };
                socket.send(Message::text(reply.to_string())).await.unwrap();
            }
            assert!(matches!(socket.next().await, Some(Ok(Message::Close(_)))));
        };
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            tokio::join!(client, server).0
        })
        .await
        .unwrap()
    }

    #[test]
    fn activity_uses_only_matching_explicit_thread_metadata() {
        let classify = |data: Value| {
            let read: super::ActivityReply = serde_json::from_value(data).unwrap();
            read.state(THREAD)
        };
        let unknown = ("unknown", "unknown");
        for (status, expected) in [
            (
                json!({"type":"active","activeFlags":[]}),
                ("working", "unknown"),
            ),
            (
                json!({"type":"active","activeFlags":["waitingOnApproval"]}),
                ("waiting", "approval"),
            ),
            (
                json!({"type":"active","activeFlags":["waitingOnUserInput"]}),
                ("waiting", "input"),
            ),
            (
                json!({"type":"active","activeFlags":["waitingOnUserInput","waitingOnApproval"]}),
                ("waiting", "approval"),
            ),
            (json!({"type":"idle"}), ("idle", "unknown")),
            (json!({"type":"systemError"}), ("problem", "model_error")),
            (json!({"type":"notLoaded"}), ("unknown", "not_loaded")),
            (json!({"type":"active","activeFlags":["future"]}), unknown),
            (json!({"type":"active"}), unknown),
            (json!({"type":"future"}), unknown),
        ] {
            assert_eq!(
                classify(json!({"id":2,"result":{"thread":{
                    "id":THREAD,"status":status,"archived":false,"preview":"secret","turns":[{"text":"private"}]
                }}})),
                expected
            );
        }
        let archived = |id| json!({"id":2,"result":{"thread":{"id":id,"archived":true,"status":{"type":"active","activeFlags":[]}}}});
        assert_eq!(
            classify(archived(THREAD)),
            ("problem", "thread_unavailable")
        );
        assert_eq!(classify(archived(USER)), unknown);
        let error = |message| json!({"id":2,"error":{"code":-32600,"message":message}});
        assert_eq!(
            classify(error(format!("thread not loaded: {THREAD}"))),
            ("unknown", "not_loaded")
        );
        assert_eq!(
            classify(error(format!("thread not loaded: {USER}"))),
            unknown
        );
        assert_eq!(classify(error("no telemetry".to_owned())), unknown);
    }

    #[tokio::test]
    async fn activity_batches_reads_and_keeps_good_results_when_one_thread_stalls() {
        use tokio::time::{Duration, timeout};
        assert!(
            super::probe_activity(&["invalid".to_owned()])
                .await
                .is_empty()
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("control");
        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        let sessions: Vec<String> = (0..23).map(|_| uuid::Uuid::new_v4().to_string()).collect();
        let ids: Vec<&str> = sessions.iter().map(String::as_str).collect();
        let mut result: super::ActivityMap = sessions
            .iter()
            .map(|s| (s.clone(), ("unknown", "host_unavailable")))
            .collect();
        let client = async {
            let read = super::read_activity(path.to_str().unwrap(), &ids, &mut result);
            // Bound the entire exchange, not each read. One response never arrives.
            assert!(timeout(Duration::from_millis(600), read).await.is_err());
        };
        let server = async {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = accept_async(stream).await.unwrap();
            let mut held = None;
            for (index, method) in ["initialize", "initialized"]
                .into_iter()
                .chain(std::iter::repeat_n("thread/read", ids.len()))
                .enumerate()
            {
                let frame = socket.next().await.unwrap().unwrap();
                let req: Value = serde_json::from_str(frame.to_text().unwrap()).unwrap();
                assert_eq!(req["method"], method);
                let reply = match method {
                    "initialize" => json!({"id":req["id"],"result":{}}),
                    "initialized" => continue,
                    _ => {
                        let session = ids[index - 2];
                        assert_eq!(
                            req["params"],
                            json!({"threadId":session,"includeTurns":false})
                        );
                        if index == 2 {
                            continue;
                        }
                        let reply = json!({"id":req["id"],"result":{"thread":{"id":session,
                            "status":{"type":"idle"},"preview":"not requested by the client"}}});
                        if index == 3 {
                            held = Some(reply);
                            continue;
                        }
                        reply
                    }
                };
                socket.send(Message::text(reply.to_string())).await.unwrap();
                if let Some(mut out_of_order) = held.take() {
                    // A concurrent notification and replay cannot change the matching reply.
                    socket
                        .send(Message::text(
                            r#"{"method":"thread/status/changed","params":{}}"#,
                        ))
                        .await
                        .unwrap();
                    socket
                        .send(Message::text(out_of_order.to_string()))
                        .await
                        .unwrap();
                    out_of_order["result"]["thread"]["status"]["type"] = json!("systemError");
                    socket
                        .send(Message::text(out_of_order.to_string()))
                        .await
                        .unwrap();
                }
            }
            let _ = socket.next().await;
        };
        timeout(Duration::from_secs(3), async {
            tokio::join!(client, server)
        })
        .await
        .unwrap();
        assert_eq!(result[ids[0]], ("unknown", "host_unavailable"));
        for session in &ids[1..] {
            assert_eq!(result[*session], ("idle", "unknown"));
        }
    }

    #[tokio::test]
    async fn only_a_matching_active_thread_is_busy() {
        for (thread, expected) in [
            (
                json!({"id":THREAD,"status":{"type":"active","activeFlags":[]}}),
                Some(true),
            ),
            (
                json!({"id":THREAD,"status":{"type":"idle"},"archived":false}),
                Some(false),
            ),
            (
                json!({"id":THREAD,"status":{"type":"notLoaded"}}),
                Some(false),
            ),
            (
                json!({"id":THREAD,"status":{"type":"active"},"archived":true}),
                None,
            ),
            (json!({"id":USER,"status":{"type":"active"}}), None),
            (json!({"id":THREAD,"status":{"type":"future"}}), None),
        ] {
            let read = (
                "thread/read",
                json!({"threadId":THREAD,"includeTurns":false}),
                json!({"thread":thread}),
            );
            assert_eq!(exchange(vec![read]).await, expected);
        }
    }

    #[tokio::test]
    async fn only_the_recorded_submission_is_removed_even_with_identical_text() {
        let first = list(None, vec![item(USER)], Some("page2"));
        let target = list(Some("page2"), vec![item(NOTICE)], None);
        for (reply, expected) in [
            (json!({"deleted":true}), Some(true)),
            (json!({"deleted":false}), Some(false)),
            (json!({"error":{"code":-1}}), None),
            (json!({}), None),
        ] {
            let delete = (
                "thread/queue/delete",
                json!({"threadId":THREAD,"queuedSubmissionId":NOTICE}),
                reply,
            );
            assert_eq!(
                exchange(vec![first.clone(), target.clone(), target.clone(), delete]).await,
                expected
            );
        }
    }

    #[tokio::test]
    async fn malformed_or_concurrently_modified_queue_cancels_the_recheck() {
        let first = list(None, vec![item(NOTICE)], None);
        for result in [
            json!({"method":"thread/queue/changed","params":{"threadId":THREAD}}),
            json!({"threadId":USER,"data":[item(NOTICE)],"nextCursor":null}),
            json!({"data":[item(NOTICE)]}),
            json!({"data":[item(NOTICE)],"nextCursor":123}),
            json!({"data":[item(NOTICE),item(NOTICE)],"nextCursor":null}),
            json!({"data":[item(NOTICE)],"nextCursor":"new-page"}),
        ] {
            let recheck = (first.0, first.1.clone(), result);
            assert_eq!(exchange(vec![first.clone(), recheck]).await, None);
        }
    }

    #[tokio::test]
    async fn edits_consumption_and_ambiguous_scans_never_delete() {
        let original = list(None, vec![item(NOTICE)], None);
        let absent = list(None, vec![item(USER)], None);
        assert_eq!(exchange(vec![absent.clone()]).await, Some(false));
        assert_eq!(exchange(vec![original.clone(), absent]).await, Some(false));
        for (pointer, value) in [
            ("/input/0/text", json!(format!("{TEXT} "))),
            ("/input/0/type", json!("image")),
            ("/input/0/text_elements", json!([{}])),
            ("/input", json!([item(NOTICE)["input"][0],{"type":"image"}])),
            ("/responsesapiClientMetadata", json!({"source":"user"})),
            ("/clientUserMessageId", json!("invalid")),
        ] {
            let mut item = item(NOTICE);
            *item.pointer_mut(pointer).unwrap() = value;
            let changed = list(None, vec![item], None);
            assert_eq!(exchange(vec![changed.clone()]).await, Some(false));
            assert_eq!(exchange(vec![original.clone(), changed]).await, Some(false));
        }
        let reordered = vec![
            list(None, vec![item(USER), item(NOTICE)], None),
            list(None, vec![item(NOTICE), item(USER)], None),
        ];
        assert_eq!(exchange(reordered).await, Some(false));
        let mut replaced = item(NOTICE);
        replaced["clientUserMessageId"] = json!(USER);
        assert_eq!(
            exchange(vec![original, list(None, vec![replaced], None)]).await,
            Some(false)
        );
        let first = list(None, vec![item(NOTICE)], Some("x"));
        for bad in [
            list(Some("x"), vec![item(NOTICE)], None),
            list(Some("x"), vec![], Some("x")),
            list(Some("x"), vec![json!({})], None),
        ] {
            assert_eq!(exchange(vec![first.clone(), bad]).await, None);
        }
    }

    #[tokio::test]
    async fn invalid_identifiers_and_hashes_do_not_attempt_cleanup() {
        let missing = Path::new("/no-such-codex");
        for (thread, id, digest) in [
            ("thread", NOTICE, &[0; 32][..]),
            (THREAD, "#000062", &[0; 32]),
            (THREAD, NOTICE, &[0; 31]),
        ] {
            assert_eq!(
                super::remove_notice(missing, thread, id, digest).await,
                Some(false)
            );
        }
    }

    #[tokio::test]
    async fn preflight_reads_only_thread_metadata_and_rejects_mismatches() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("control");
        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        for (id, archived, expected) in [
            ("selected", false, "queue_ready"),
            ("other", false, "thread_unverified"),
            ("selected", true, "thread_unverified"),
        ] {
            let server = async {
                let (stream, _) = listener.accept().await.unwrap();
                let mut socket = accept_async(stream).await.unwrap();
                for method in ["initialize", "initialized", "thread/read"] {
                    let frame = socket.next().await.unwrap().unwrap();
                    let req: Value = serde_json::from_str(frame.to_text().unwrap()).unwrap();
                    assert_eq!(req["method"], method);
                    if method == "initialized" {
                        continue;
                    }
                    if method == "thread/read" {
                        assert_eq!(
                            req["params"],
                            json!({"threadId":"selected","includeTurns":false})
                        );
                    }
                    let reply =
                        json!({"id":req["id"],"result":{"thread":{"id":id,"archived":archived}}});
                    socket.send(Message::text(reply.to_string())).await.unwrap();
                }
                assert!(matches!(socket.next().await, Some(Ok(Message::Close(_)))));
            };
            let (response, _) =
                tokio::join!(super::thread(path.to_str().unwrap(), "selected"), server);
            assert_eq!(response, Some(expected));
        }
    }
}
