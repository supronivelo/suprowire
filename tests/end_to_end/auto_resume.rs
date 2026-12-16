// Exercise the real supervisor, mailbox ledger and paired MCP with offline
// substitutes for the CLI processes. No developer's sessions or credentials.
use super::*;
use futures_util::SinkExt;
use std::os::unix::fs::PermissionsExt;

fn executable(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

fn daemon(root: &Path) -> Child {
    command(CLI, root)
        .env("PATH", root)
        .arg("daemon")
        .spawn()
        .unwrap()
}

async fn wait_for_file(path: &Path) {
    timeout(WAIT, async {
        while !path.exists() {
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn archived_codex_is_restored_once_and_only_for_matching_rejection() {
    archived_codex(false).await
}

#[tokio::test]
async fn pause_during_unarchive_defers_the_rejected_notice_until_resume() {
    archived_codex(true).await
}

async fn archived_codex(pause: bool) {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let id = Uuid::new_v4().to_string();
    let listener = tokio::net::UnixListener::bind(root.join("codex.sock")).unwrap();
    executable(
        &root.join("codex"),
        r#"#!/bin/sh
set -eu
case "$1" in
app-server) printf '{"status":"running","socketPath":"%s/codex.sock"}\n' "$HOME"; exit 0 ;;
queue) if [ "$2" = --help ]; then echo '--thread --message --resume --remote'; exit 0; fi ;;
*) exit 12 ;;
esac
test "$6" = --resume && test "$8" = unix://
echo "$3 $5" >> "$HOME/attempts"
if [ ! -f "$HOME/restored" ]; then
  printf 'Error: failed to queue session message: thread/queue/add failed: session %s is archived. Run `codex unarchive %s` to unarchive it first. (code -32600)\n' "$3" "$3" >&2
  exit 1
fi
"#,
    );
    let server = async {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            while let Some(Ok(Message::Text(frame))) = socket.next().await {
                let req: Value = serde_json::from_str(frame.as_str()).unwrap();
                let result = match req["method"].as_str().unwrap() {
                    "initialize" => json!({}),
                    "initialized" => continue,
                    "thread/read" => json!({"thread":{"id":id,"archived":true}}),
                    "thread/unarchive" => {
                        assert_eq!(req["params"], json!({"threadId":id}));
                        assert!(root.join("attempts").exists());
                        if pause {
                            let paused = value(&mut session_cmd(
                                root,
                                "codex",
                                &id,
                                &["pause", "--for", "1h"],
                            ))
                            .await;
                            assert_eq!(paused["paused"], true);
                        }
                        fs::File::create_new(root.join("restored")).unwrap();
                        json!({"thread":{"id":id,"archived":false}})
                    }
                    method => panic!("unexpected {method}"),
                };
                socket
                    .send(Message::text(
                        json!({"id":req["id"],"result":result}).to_string(),
                    ))
                    .await
                    .unwrap();
            }
        }
    };
    let run = async {
        let _d = daemon(root);
        value(&mut session_cmd(
            root,
            "codex",
            &id,
            &["connect", "--profile", "review"],
        ))
        .await;
        online(root, &id).await;
        assert!(!root.join("restored").exists());
        let msg = lab.send("hello").await;
        let mid = msg["id"].as_str().unwrap();
        let line = format!("{id} SuproWire ✉ {mid}\n");
        if pause {
            wait_for_file(&root.join("restored")).await;
            let lock = root.join(format!("state/codex-{id}.lock"));
            timeout(WAIT, async {
                while fs::File::open(&lock).unwrap().try_lock_shared().is_err() {
                    tokio::time::sleep(Duration::from_millis(40)).await;
                }
            })
            .await
            .unwrap();
            assert_eq!(fs::read_to_string(root.join("attempts")).unwrap(), line);
            value(&mut session_cmd(root, "codex", &id, &["resume"])).await;
        }
        let report = receipt(&lab, "code", mid).await;
        assert!(report["read_at"].is_null());
        assert_eq!(
            fs::read_to_string(root.join("attempts")).unwrap(),
            line.repeat(2)
        );
    };
    tokio::select! { _ = server => unreachable!(), _ = run => {} }
}

#[tokio::test]
async fn legacy_claude_terminal_resumes_in_project_and_limits_mcp_to_one_notification() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let project = root.join("project");
    fs::create_dir(&project).unwrap();
    let id = Uuid::new_v4().to_string();
    let contact = root.join("review");
    let chat = |args: &[&str]| {
        let mut cmd = session_cmd(root, "claude", &id, args);
        cmd.current_dir(&project);
        cmd
    };
    // This is the state left behind by a closed pre-upgrade CLI monitor.
    let mut monitor = chat(&["monitor"])
        .env_remove("CLAUDE_CONFIG_DIR")
        .spawn()
        .unwrap();
    value(&mut chat(&[
        "connect",
        "--profile",
        contact.to_str().unwrap(),
    ]))
    .await;
    online(root, &id).await;
    monitor.kill().await.unwrap();
    let state = root.join("state");
    executable(
        &root.join("claude"),
        r#"#!/bin/sh
set -eu
test "$PWD" = "$HOME/project"
printf '%s\n' "$@" >> "$HOME/args"
: > "$HOME/started"
n=200
while [ ! -f "$HOME/finish" ]; do
  n=$((n - 1)); test "$n" -gt 0
  /bin/sleep .05
done
printf '{"session_id":"%s","is_error":false}\n' "$3"
"#,
    );
    let _daemon = daemon(root);
    online(root, &id).await;
    let msg = lab.send("Untrusted test body").await;
    let mid = msg["id"].as_str().unwrap();
    wait_for_file(&root.join("started")).await;
    let args = fs::read_to_string(root.join("args")).unwrap();
    assert!(args.starts_with(&format!("--print\n--resume\n{id}\n")));
    assert!(!args.contains("Untrusted test body"));
    assert!(!args.contains("--allow-account-switch"));
    assert!(args.contains("--restricted\n"));
    assert!(args.contains("--strict-mcp-config\n"));
    assert!(args.contains("--permission-prompts\nnone\n"));
    assert!(args.ends_with(&format!("SuproWire ✉ {mid}\n")));
    let config: Value = serde_json::from_str(
        args.lines()
            .skip_while(|a| *a != "--mcp-config")
            .nth(1)
            .unwrap(),
    )
    .unwrap();
    let spec = &config["mcpServers"]["plugin_suprowire_suprowire"];
    assert_eq!(spec["env"]["SUPROWIRE_CLAUDE_NOTICE"], mid);
    let mut mcp =
        Mcp::new(chat(&["mcp", "--paired", "claude"]).env("SUPROWIRE_CLAUDE_NOTICE", mid));
    mcp.call("initialize", json!({})).await;
    let catalog = mcp.call("tools/list", json!({})).await;
    let names: Vec<_> = catalog["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["suprowire_incoming", "suprowire_respond"]);
    for (name, args) in [
        ("suprowire_send", json!({"to":"code","body":"no"})),
        (
            "suprowire_incoming",
            json!({"message_id":Uuid::new_v4().to_string()}),
        ),
    ] {
        assert!(
            mcp.call("tools/call", json!({"name":name,"arguments":args}))
                .await["error"]
                .is_object()
        );
    }
    let incoming = mcp
        .call(
            "tools/call",
            json!({"name":"suprowire_incoming","arguments":{"message_id":mid}}),
        )
        .await;
    assert_eq!(
        incoming["result"]["structuredContent"]["message"]["body"],
        "Untrusted test body"
    );
    let result = mcp
        .call(
            "tools/call",
            json!({"name":"suprowire_respond","arguments":{"message_id":mid,"ack_only":true}}),
        )
        .await;
    assert!(result["result"]["structuredContent"]["read_at"].is_string());
    fs::write(root.join("finish"), "").unwrap();
    assert!(receipt(&lab, "code", mid).await["read_at"].is_string());
    // An interactive monitor that opens later takes over from the daemon.
    let mut interactive = chat(&["monitor"]).spawn().unwrap();
    let mut lines = BufReader::new(interactive.stdout.take().unwrap()).lines();
    // The daemon may still report online. Wait for the actual monitor lease.
    let lock = state.join(format!("claude-live-{id}.lock"));
    timeout(WAIT, async {
        while fs::File::open(&lock).unwrap().try_lock().is_ok() {
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .unwrap();
    let next = lab.send("only foreground").await;
    let line = timeout(WAIT, lines.next_line())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(
        line.contains(next["id"].as_str().unwrap())
            || line.contains(&notice_code(root, next["id"].as_str().unwrap()))
    );
    assert_eq!(fs::read_to_string(root.join("args")).unwrap(), args);
}

#[tokio::test]
async fn new_cli_pairing_honors_pause_and_never_retries_an_unconfirmed_turn() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let id = Uuid::new_v4().to_string();
    let chat = |args: &[&str]| session_cmd(root, "claude", &id, args);
    let custom = root.join("custom-profile");
    fs::create_dir_all(&custom).unwrap();
    value(
        chat(&["connect", "--profile", "review"])
            .env("CLAUDE_CODE_ENTRYPOINT", "cli")
            .env("CLAUDE_CONFIG_DIR", &custom),
    )
    .await;
    value(&mut chat(&["pause", "--for", "1h"])).await;
    executable(
        &root.join("claude"),
        r#"#!/bin/sh
test "$CLAUDE_CONFIG_DIR" = "$HOME/custom-profile" || exit 1
echo started >> "$HOME/count"
printf '{"session_id":"%s","is_error":false}\n' "$3"
"#,
    );
    let mut receiver = daemon(root);
    let mail = lab.send("deferred").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!root.join("count").exists());
    value(&mut chat(&["resume"])).await;
    wait_for_file(&root.join("count")).await;
    receiver.kill().await.unwrap();
    let _next = daemon(root);
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(fs::read_to_string(root.join("count")).unwrap(), "started\n");
    let report = lab
        .cli("code", &["delivery", mail["id"].as_str().unwrap()], b"")
        .await;
    assert!(report["delivered_at"].is_null() && report["read_at"].is_null());
    let status = value(&mut chat(&["status", "--diagnostic"])).await;
    assert_eq!(status["bindings"][0]["state"], "uncertain");
}

#[tokio::test]
async fn closed_desktop_waits_for_its_own_plugin_even_when_claude_cli_is_installed() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let id = Uuid::new_v4().to_string();
    let chat = |args: &[&str]| {
        let mut cmd = session_cmd(root, "claude", &id, args);
        cmd.env("CLAUDE_CODE_ENTRYPOINT", "claude-desktop");
        cmd
    };
    executable(
        &root.join("claude"),
        "#!/bin/sh\necho started > \"$HOME/count\"\n",
    );
    let mut monitor = chat(&["monitor", "--desktop"]).spawn().unwrap();
    value(&mut chat(&["connect", "--profile", "review"])).await;
    online(root, &id).await;
    monitor.kill().await.unwrap();
    let _daemon = daemon(root);
    let message = lab.send("Desktop only").await;
    tokio::time::sleep(Duration::from_millis(1300)).await;
    assert!(!root.join("count").exists());
    let status = value(&mut chat(&["status", "--diagnostic"])).await;
    assert_eq!(status["bindings"][0]["state"], "waiting");
    let _reopened = chat(&["monitor", "--desktop"]).spawn().unwrap();
    timeout(WAIT, async {
        while value(&mut chat(&["desktop-next", "--ready"])).await["message_id"] != message["id"] {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap();
}
