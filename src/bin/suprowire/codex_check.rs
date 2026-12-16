//! Codex daemon access. Probes only read thread metadata. Only delivery may
//! unarchive a thread, and cleanup requires a verified queue submission ID.
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{process::Command, time::timeout};

#[cfg(unix)]
mod queue;
#[cfg(unix)]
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

pub async fn check(program: &Path, session: &str) -> &'static str {
    timeout(PROBE_TIMEOUT, probe(program, session))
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

async fn probe(program: &Path, _session: &str) -> Option<&'static str> {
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
        let info = daemon(program).await?;
        if info["status"] != "running" {
            return Some("daemon_unavailable");
        }
        thread(info["socketPath"].as_str()?, _session).await
    }
    #[cfg(not(unix))]
    None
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

    async fn request(&mut self, method: &str, params: Value) -> Option<Value> {
        self.id += 1;
        let req = json!({"method":method,"id":self.id,"params":params});
        self.socket
            .send(Message::text(req.to_string()))
            .await
            .ok()?;
        while let Some(Ok(frame)) = self.socket.next().await {
            let Message::Text(text) = frame else { continue };
            let mut reply: Value = serde_json::from_str(&text).ok()?;
            if reply.get("id").is_none() && reply["method"].is_string() {
                // Discard a scan if Codex reports a concurrent queue mutation.
                if reply["method"] == "thread/queue/changed" && method == "thread/queue/list" {
                    return None;
                }
                continue;
            }
            if reply["id"] != self.id
                || reply.get("error").is_some()
                || !reply["result"].is_object()
            {
                return None;
            }
            return Some(reply["result"].take());
        }
        None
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
        activity(info, session)
    })
    .await
    .ok()?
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
pub async fn active(_: &Path, _: &str) -> Option<bool> {
    None
}

#[cfg(not(unix))]
pub async fn remove_notice(_: &Path, _: &str, _: &str, _: &[u8]) -> Option<bool> {
    None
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
                let result =
                    super::queue::remove(&mut rpc, THREAD, NOTICE, &Sha256::digest(TEXT)).await;
                let _ = rpc.socket.close(None).await;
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
