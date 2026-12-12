//! Metadata-only preflight. Never queue a test prompt, resume a session or
//! read any turns to discover whether the selected chat exists.
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{process::Command, time::timeout};

pub async fn check(program: &Path, session: &str) -> &'static str {
    timeout(Duration::from_millis(1800), probe(program, session))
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
        let data = inspect(program, &["app-server", "daemon", "version"]).await?;
        let info: serde_json::Value = serde_json::from_slice(&data).ok()?;
        if info["status"] != "running" {
            return Some("daemon_unavailable");
        }
        let path = info["socketPath"].as_str()?;
        if !Path::new(path).is_absolute() {
            return None;
        }
        thread(path, _session).await
    }
    #[cfg(not(unix))]
    None
}

#[cfg(unix)]
async fn thread(path: &str, session: &str) -> Option<&'static str> {
    use futures_util::{SinkExt, StreamExt};
    use serde_json::{Value, json};
    use tokio_tungstenite::{client_async, tungstenite::Message};

    let stream = tokio::net::UnixStream::connect(path).await.ok()?;
    let (mut socket, _) = client_async("ws://localhost/", stream).await.ok()?;
    let init = json!({"method":"initialize","id":1,"params":{"clientInfo":{
        "name":"suprowire","version":env!("CARGO_PKG_VERSION")}}});
    socket.send(Message::text(init.to_string())).await.ok()?;
    let mut initialized = false;
    while let Some(Ok(frame)) = socket.next().await {
        let Message::Text(text) = frame else { continue };
        let reply: Value = serde_json::from_str(&text).ok()?;
        if !initialized && reply["id"] == 1 && reply["result"].is_object() {
            initialized = true;
            socket
                .send(Message::text(json!({"method":"initialized"}).to_string()))
                .await
                .ok()?;
            let read = json!({"method":"thread/read","id":2,"params":{"threadId":session,"includeTurns":false}});
            socket.send(Message::text(read.to_string())).await.ok()?;
        } else if initialized && reply["id"] == 2 {
            let _ = socket.close(None).await;
            let info = &reply["result"]["thread"];
            return Some(if info["id"] == session && info["archived"] != true {
                "queue_ready"
            } else {
                "thread_unverified"
            });
        } else if reply.get("error").is_some() {
            break;
        }
    }
    None
}

#[cfg(all(test, unix))]
mod tests {
    use futures_util::{SinkExt, StreamExt};
    use serde_json::{Value, json};
    use tokio_tungstenite::{accept_async, tungstenite::Message};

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
