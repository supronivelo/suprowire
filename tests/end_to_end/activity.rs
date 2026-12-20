//! Simulate local Codex and Claude Desktop status with real SuproWire receivers.
use super::*;

const AGENT: &str = "alice/team/code";

#[cfg(target_os = "linux")]
#[tokio::test]
async fn desktop_and_status_share_volatile_observations_without_writing_the_pairing() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let Ok(runtime) = tempfile::tempdir_in("/dev/shm") else {
        return;
    };
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(runtime.path(), fs::Permissions::from_mode(0o700)).unwrap();
    if rustix::fs::statfs(runtime.path()).unwrap().f_type != 0x0102_1994 {
        return;
    }
    let session = Uuid::new_v4().to_string();
    let chat = |args: &[&str]| {
        let mut cmd = session_cmd(root, "claude", &session, args);
        cmd.env("XDG_RUNTIME_DIR", runtime.path());
        cmd
    };
    value(&mut chat(&["connect", "--profile", "code"])).await;
    let mut monitor = chat(&["internal", "monitor", "--desktop"]).spawn().unwrap();
    let status = async || value(&mut chat(&["status", "--diagnostic"])).await;
    timeout(WAIT, async {
        while status().await["bindings"][0]["state"] != "online" {
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .unwrap();
    value(&mut chat(&["internal", "desktop-activity", "working"])).await;
    let local = value(&mut chat(&["activity"])).await;
    assert_eq!(local["bindings"][0]["activity"], "working");
    let state = root.join("state");
    let db = rusqlite::Connection::open(state.join("bindings.db")).unwrap();
    let (generation, stored): (String, String) = db
        .query_row(
            "SELECT generation, state FROM bindings WHERE session=?",
            [&session],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(stored, "waiting");
    let dir = runtime
        .path()
        .read_dir()
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    for kind in ["activity", "receiver"] {
        let name = format!("{kind}-{generation}");
        assert!(dir.join(&name).is_file());
        assert!(!state.join(&name).exists());
    }
    monitor.kill().await.unwrap();
    assert_eq!(status().await["bindings"][0]["state"], "waiting");
    value(&mut chat(&["disconnect"])).await;
    assert_eq!(dir.read_dir().unwrap().count(), 0);
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test]
async fn sleeping_codex_stays_online_and_wakes_on_the_same_connection() {
    use futures_util::SinkExt;
    use std::{cell::Cell, os::unix::fs::PermissionsExt};

    let lab = Lab::new().await;
    let root = lab.root.path();
    let session = Uuid::new_v4().to_string();
    // Register the observer on its own installation with independent keys.
    let peer_home = tempdir().unwrap();
    let observer = || command(CLI, peer_home.path());
    let invite = lab.cli("owner", &["workspace", "invite", "bob"], b"").await;
    success(
        execute(
            observer().args(["internal", "enroll", "--profile", "bob"]),
            invite["link"].as_str().unwrap().as_bytes(),
        )
        .await,
    );
    value(observer().args([
        "internal",
        "register",
        "qa",
        "--visibility",
        "shared",
        "--out",
        "qa",
        "--profile",
        "bob",
    ]))
    .await;
    let home = root.join(".codex/app-server-control");
    fs::create_dir_all(&home).unwrap();
    let path = home.join("app-server-control.sock");
    let listener = tokio::net::UnixListener::bind(&path).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
    let status = Cell::new("notLoaded");
    let host = async {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            while let Some(Ok(Message::Text(frame))) = socket.next().await {
                let req: Value = serde_json::from_str(&frame).unwrap();
                let result = match req["method"].as_str().unwrap() {
                    "initialize" => json!({}),
                    "initialized" => continue,
                    "thread/read" => {
                        assert_eq!(
                            req["params"],
                            json!({"threadId":session,"includeTurns":false})
                        );
                        json!({"thread":{"id":session,"status":{"type":status.get()}}})
                    }
                    method => panic!("unexpected Codex method: {method}"),
                };
                let reply = json!({"id": req["id"], "result":result});
                socket.send(Message::text(reply.to_string())).await.unwrap();
            }
        }
    };
    let check = async {
        let _daemon = fake_codex(root);
        value(&mut session_cmd(
            root,
            "codex",
            &session,
            &["connect", "--profile", "code"],
        ))
        .await;
        value(&mut session_cmd(
            root,
            "codex",
            &session,
            &["activity", "--share", "contacts"],
        ))
        .await;
        online(root, &session).await;
        let verify = async |signal: &str, reason: &str| {
            let local = value(command(CLI, root).arg("activity")).await;
            let row = &local["bindings"][0];
            assert_eq!(row["agent"], AGENT);
            assert_eq!(row["activity"], signal);
            assert_eq!(row["activity_reason"], reason);
            timeout(WAIT + Duration::from_secs(12), async {
                loop {
                    let contacts = value(observer().args(["contacts", "--profile", "qa"])).await;
                    let peer = &contacts["contacts"][0];
                    assert_eq!(peer["agent"], AGENT);
                    assert_eq!(peer["state"], "online");
                    if peer["activity"] == signal {
                        assert!(matches!(peer["activity_ttl"].as_u64(), Some(1..=45)));
                        assert_eq!(
                            peer,
                            &json!({
                                "agent":AGENT, "client":"codex", "state":"online", "activity":signal,
                                "activity_ttl":peer["activity_ttl"]
                            })
                        );
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
            })
            .await
            .expect("missing shared Codex status");
        };
        verify("sleeping", "not_loaded").await;
        {
            // The CLI daemon still says notLoaded. Desktop owns this exact
            // thread in a different process from both SuproWire clients.
            let dir = root.join(".codex/thread-writer-locks");
            fs::create_dir(&dir).unwrap();
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
            let writer = fs::File::create(dir.join(format!("{session}.lock"))).unwrap();
            writer
                .set_permissions(fs::Permissions::from_mode(0o600))
                .unwrap();
            // The chat was branched: the thread ID ends with a failed turn
            // of the abandoned branch, the current one has its own ID.
            let branch = Uuid::new_v4().to_string();
            let path = root.join(".codex/state_5.sqlite");
            let state = rusqlite::Connection::open(&path).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
            assert_eq!(
                state
                    .execute(
                        "UPDATE threads SET rollout_path=? WHERE id=?",
                        [
                            &format!("/s/rollout-2026-12-18T14-03-07-{session}_{branch}.jsonl"),
                            &session,
                        ],
                    )
                    .unwrap(),
                1
            );
            let path = root.join(".codex/thread_history_1.sqlite");
            let db = rusqlite::Connection::open(&path).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
            db.execute_batch(
                "CREATE TABLE thread_turns(thread_id,rollout_ordinal,status,completed_at);
                 CREATE INDEX idx_thread_turns_page ON thread_turns(thread_id,rollout_ordinal);",
            )
            .unwrap();
            db.execute(
                "INSERT INTO thread_turns VALUES (?,1,'failed',1)",
                [&session],
            )
            .unwrap();
            db.execute(
                "INSERT INTO thread_turns VALUES (?,1,'inProgress',NULL)",
                [&branch],
            )
            .unwrap();
            writer.try_lock().unwrap();
            verify("working", "unknown").await;
            db.execute(
                "UPDATE thread_turns SET status='completed', completed_at=2 WHERE thread_id=?",
                [&branch],
            )
            .unwrap();
            verify("idle", "unknown").await;
            // A stale row alone cannot keep an unloaded chat busy.
            writer.unlock().unwrap();
            db.execute(
                "INSERT INTO thread_turns VALUES (?,2,'inProgress',NULL)",
                [&branch],
            )
            .unwrap();
            verify("sleeping", "not_loaded").await;
        }
        status.set("idle");
        verify("idle", "unknown").await;
        assert!(!root.join(format!("{session}.log")).exists());
    };
    tokio::select! {
        _ = host => unreachable!(),
        _ = check => {}
    }
}

#[tokio::test]
async fn desktop_activity_only_tracks_the_paired_live_session() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let session = Uuid::new_v4().to_string();
    let chat = |args: &[&str]| session_cmd(root, "claude", &session, args);
    let local = || async { value(command(CLI, root).arg("activity")).await };
    value(&mut chat(&["connect", "--profile", "code"])).await;
    let mut monitor = chat(&["internal", "monitor", "--desktop"]).spawn().unwrap();
    online(root, &session).await;
    value(&mut chat(&["internal", "desktop-next", "--ready"])).await;
    value(&mut chat(&["internal", "desktop-activity", "working"])).await;

    let other = Uuid::new_v4().to_string();
    for args in [
        &["internal", "desktop-activity", "idle"][..],
        &["activity", "--share", "contacts"],
    ] {
        let out = execute(&mut session_cmd(root, "claude", &other, args), b"").await;
        assert!(!out.status.success());
        if args[0] == "desktop-activity" {
            assert_eq!(out.status.code(), Some(3));
        }
    }

    let snapshot = local().await;
    let generation = snapshot["bindings"][0]["generation"].as_str().unwrap();
    assert!(Uuid::parse_str(generation).is_ok());
    let expected = |state: &str, reason: &str| {
        json!({"bindings":[{
            "agent":AGENT,"client":"claude","generation":generation,
            "activity":state,"activity_reason":reason,"sharing":"owner"
        }]})
    };
    assert_eq!(snapshot, expected("working", "unknown"));
    value(&mut chat(&["internal", "desktop-activity", "waiting"])).await;
    assert_eq!(local().await, expected("waiting", "input"));
    value(&mut chat(&["internal", "desktop-activity", "unknown"])).await;
    assert_eq!(local().await, expected("unknown", "unknown"));
    value(&mut chat(&["internal", "desktop-activity", "idle"])).await;
    value(&mut chat(&["internal", "desktop-next", "--blocked"])).await;
    assert_eq!(local().await, expected("problem", "host_unavailable"));
    value(&mut chat(&["internal", "desktop-next", "--ready"])).await;
    assert_eq!(local().await, expected("idle", "unknown"));
    // A cached observation alone must not keep an inactive chat visible.
    monitor.kill().await.unwrap();
    assert_eq!(local().await, json!({"bindings":[]}));
}

#[tokio::test]
async fn desktop_activity_is_shared_only_with_the_selected_audience() {
    let lab = team_with_private_and_shared_contacts().await;
    let root = lab.root.path();
    let session = Uuid::new_v4().to_string();
    let chat = |args: &[&str]| session_cmd(root, "claude", &session, args);
    value(&mut chat(&["connect", "--profile", "code"])).await;
    value(&mut chat(&["internal", "desktop-activity", "working"])).await;

    // A new connection reports immediately. Exercise persisted preferences
    // without sleeping through a full refresh interval for each choice.
    for choice in [None, Some("off"), Some("contacts")] {
        if let Some(choice) = choice {
            let result = value(&mut chat(&["activity", "--share", choice])).await;
            assert_eq!(result, json!({"agent":AGENT,"sharing":choice}));
        }
        let sharing = choice.unwrap_or("owner");
        let mut monitor = chat(&["internal", "monitor", "--desktop"]).spawn().unwrap();
        online(root, &session).await;
        // A busy local database can defer the initial report to the next tick.
        let owner = timeout(WAIT + Duration::from_secs(10), async {
            loop {
                let directory = lab.cli("owner", &["workspace", "agents"], b"").await;
                let row = &directory["agents"][0];
                if row["state"] == "online" && (sharing == "off" || row["activity"] == "working") {
                    break row.clone();
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("receiver did not publish its activity");
        let local = value(command(CLI, root).arg("activity")).await;
        assert_eq!(local["bindings"][0]["sharing"], sharing);
        assert_eq!(owner["agent"], AGENT);
        if sharing == "off" {
            assert!(owner.get("activity").is_none());
            assert!(owner.get("activity_ttl").is_none());
        } else {
            assert!(matches!(owner["activity_ttl"].as_u64(), Some(1..=45)));
        }

        let directory = lab.cli("qa", &["contacts"], b"").await;
        let contact = &directory["contacts"][0];
        // Contacts see the client, never the computer.
        let mut expected = json!({"agent":AGENT,"client":"claude","state":"online"});
        if sharing == "contacts" {
            assert!(matches!(contact["activity_ttl"].as_u64(), Some(1..=45)));
            expected["activity"] = json!("working");
            expected["activity_ttl"] = contact["activity_ttl"].clone();
        }
        assert_eq!(contact, &expected);
        // A private address of the other member cannot see this pairing.
        let private = lab.cli("other", &["contacts"], b"").await;
        assert!(
            private["contacts"]
                .as_array()
                .unwrap()
                .iter()
                .all(|c| c["agent"] != AGENT)
        );
        if choice == Some("contacts") {
            lab.cli(
                "owner",
                &["workspace", "visibility", "code", "private"],
                b"",
            )
            .await;
            let shared = lab.cli("qa", &["contacts"], b"").await;
            assert!(
                shared["contacts"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|c| c["agent"] != AGENT)
            );
            let directory = lab.cli("owner", &["workspace", "agents"], b"").await;
            assert_eq!(directory["agents"][0]["activity"], "working");
            lab.cli("owner", &["workspace", "visibility", "code", "shared"], b"")
                .await;
        }
        monitor.kill().await.unwrap();
        timeout(WAIT, async {
            while lab.cli("qa", &["contacts"], b"").await["contacts"][0]["state"] != "offline" {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn replacing_a_chat_preserves_the_audience_but_removes_observations() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let state = root.join("state");
    let chat = |session: &str, args: &[&str]| session_cmd(root, "claude", session, args);
    let [first, second] = std::array::from_fn(|_| Uuid::new_v4().to_string());
    let saved = || {
        std::fs::read_dir(&state)
            .unwrap()
            .flatten()
            .filter(|f| {
                f.file_name()
                    .to_str()
                    .is_some_and(|s| s.starts_with("activity-") && s != "activity-not-a-pairing")
            })
            .count()
    };
    let initial = value(&mut chat(&first, &["connect", "--profile", "code"])).await;
    // Activity is visible only to the owner until the user shares it.
    assert_eq!(initial["activity_sharing"], "owner");
    assert!(initial.get("activity_notice").is_none());
    value(&mut chat(&first, &["activity", "--share", "contacts"])).await;
    let shared = value(&mut chat(&first, &["connect", "--profile", "code"])).await;
    assert_eq!(shared["activity_sharing"], "contacts");
    assert!(
        shared["activity_notice"]
            .as_str()
            .unwrap()
            .contains("--share off")
    );
    std::fs::write(state.join("activity-not-a-pairing"), "keep").unwrap();
    value(&mut chat(&first, &["activity", "--share", "owner"])).await;
    value(&mut chat(
        &first,
        &["internal", "desktop-activity", "working"],
    ))
    .await;
    value(&mut chat(&first, &["connect", "--profile", "code"])).await;
    assert_eq!(saved(), 1);
    let moved = value(&mut chat(
        &second,
        &["connect", "--profile", "code", "--replace"],
    ))
    .await;
    assert_eq!(saved(), 0);
    assert_eq!(moved["activity_sharing"], "owner");
    assert!(moved.get("activity_notice").is_none());
    value(&mut chat(&second, &["activity", "--share", "off"])).await;
    value(&mut chat(
        &second,
        &["internal", "desktop-activity", "idle"],
    ))
    .await;
    assert_eq!(saved(), 1);
    value(&mut chat(&second, &["disconnect"])).await;
    assert_eq!(saved(), 0);
    let restored = value(&mut chat(&first, &["connect", "--profile", "code"])).await;
    assert_eq!(restored["activity_sharing"], "off");
    let status = value(&mut chat(&first, &["status", "--diagnostic"])).await;
    assert_eq!(status["bindings"][0]["activity_sharing"], "off");
    assert_eq!(saved(), 0);
    assert!(state.join("activity-not-a-pairing").exists());
}

#[tokio::test]
async fn a_remote_receiver_does_not_inherit_the_local_sharing_label() {
    let lab = Lab::new().await;
    lab.cli("owner", &["internal", "setup"], b"").await;
    let session = Uuid::new_v4().to_string();
    let chat = |args: &[&str]| session_cmd(lab.root.path(), "claude", &session, args);
    let initial = value(&mut chat(&["connect", "--profile", "code"])).await;
    assert_eq!(initial["activity_sharing"], "owner");
    let (mut socket, _) = connect_async(lab.ws("code")).await.unwrap();
    assert!(socket.next().await.unwrap().is_ok());
    // The overview reads the receiver state from the server.
    let remote = value(&mut chat(&["status", "--json"])).await;
    let row = remote["chats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["agent"] == AGENT)
        .unwrap();
    assert_eq!(row["state"], "online");
    assert!(row.get("activity_sharing").is_none());
    assert!(row.get("activity_notice").is_none());
    socket.close(None).await.unwrap();
}

#[tokio::test]
async fn a_receiver_starting_on_this_computer_keeps_the_local_row() {
    let lab = Lab::new().await;
    lab.cli("owner", &["internal", "setup"], b"").await;
    let session = Uuid::new_v4().to_string();
    let chat = |args: &[&str]| session_cmd(lab.root.path(), "claude", &session, args);
    value(&mut chat(&["connect", "--profile", "code"])).await;
    let this = value(&mut chat(&["computer"])).await["computer"].clone();
    let row = |status: &Value| {
        status["chats"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["agent"] == AGENT)
            .unwrap()
            .clone()
    };
    let before = row(&value(&mut chat(&["status", "--json"])).await);
    assert_ne!(before["state"], "online", "{before}");
    assert!(before["next_step"].is_string(), "{before}");
    // The server sees a receiver of this computer before the chat records
    // it, as when a receiver starts. It is not a chat on another computer.
    let mut request = lab.ws("code");
    request
        .headers_mut()
        .insert("suprowire-client", "claude".parse().unwrap());
    request.headers_mut().insert(
        suprowire::computer::HEADER,
        suprowire::computer::header(this["id"].as_str().unwrap(), this["name"].as_str().unwrap())
            .parse()
            .unwrap(),
    );
    let (mut socket, _) = connect_async(request).await.unwrap();
    assert!(socket.next().await.unwrap().is_ok());
    assert_eq!(row(&value(&mut chat(&["status", "--json"])).await), before);
    socket.close(None).await.unwrap();
}

#[tokio::test]
async fn a_chat_on_another_computer_shows_that_computers_name() {
    let lab = Lab::new().await;
    lab.cli("owner", &["internal", "setup"], b"").await;
    let session = Uuid::new_v4().to_string();
    let chat = |args: &[&str]| session_cmd(lab.root.path(), "claude", &session, args);
    value(&mut chat(&["connect", "--profile", "code"])).await;
    let this = value(&mut chat(&["computer"])).await["computer"].clone();
    assert!(suprowire::computer::id(this["id"].as_str().unwrap()));
    assert!(this["name"].as_str().is_some_and(|name| !name.is_empty()));
    // The same address runs in a chat on another computer.
    let other = "fedcba9876543210fedcba9876543210";
    let mut request = lab.ws("code");
    request
        .headers_mut()
        .insert("suprowire-client", "codex".parse().unwrap());
    request.headers_mut().insert(
        suprowire::computer::HEADER,
        suprowire::computer::header(other, "Studio Mac")
            .parse()
            .unwrap(),
    );
    let (mut socket, _) = connect_async(request).await.unwrap();
    assert!(socket.next().await.unwrap().is_ok());
    let row = |status: &Value| {
        status["chats"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["agent"] == AGENT)
            .unwrap()
            .clone()
    };
    let status = value(&mut chat(&["status", "--json"])).await;
    assert_eq!(status["computer"], this);
    assert_eq!(row(&status)["computer"], "Studio Mac");
    // Renaming this computer leaves the other one as it was.
    let renamed = value(&mut chat(&["computer", "--name", " Work\nLaptop "])).await;
    assert_eq!(renamed["computer"]["name"], "Work Laptop");
    assert_eq!(renamed["renamed"], 1, "{renamed}");
    assert!(renamed.get("failed").is_none());
    let status = value(&mut chat(&["status", "--json"])).await;
    assert_eq!(status["computer"]["name"], "Work Laptop");
    assert_eq!(status["computer"]["id"], this["id"]);
    assert_eq!(row(&status)["computer"], "Studio Mac");
    socket.close(None).await.unwrap();
}
