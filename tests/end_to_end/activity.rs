//! Simulate Claude Desktop with its real monitor and session-bound hook commands.
use super::*;

const AGENT: &str = "alice/team/code";

#[tokio::test]
async fn desktop_activity_only_tracks_the_paired_live_session() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let session = Uuid::new_v4().to_string();
    let chat = |args: &[&str]| session_cmd(root, "claude", &session, args);
    let local = || async { value(command(CLI, root).arg("activity")).await };
    value(&mut chat(&["connect", "--profile", "code"])).await;
    let mut monitor = chat(&["monitor", "--desktop"]).spawn().unwrap();
    online(root, &session).await;
    value(&mut chat(&["desktop-next", "--ready"])).await;
    value(&mut chat(&["desktop-activity", "working"])).await;

    let other = Uuid::new_v4().to_string();
    for args in [
        &["desktop-activity", "idle"][..],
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
            "activity":state,"activity_reason":reason,"sharing":"contacts"
        }]})
    };
    assert_eq!(snapshot, expected("working", "unknown"));
    value(&mut chat(&["desktop-activity", "waiting"])).await;
    assert_eq!(local().await, expected("waiting", "input"));
    value(&mut chat(&["desktop-activity", "unknown"])).await;
    assert_eq!(local().await, expected("unknown", "unknown"));
    value(&mut chat(&["desktop-activity", "idle"])).await;
    value(&mut chat(&["desktop-next", "--blocked"])).await;
    assert_eq!(local().await, expected("problem", "host_unavailable"));
    value(&mut chat(&["desktop-next", "--ready"])).await;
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
    value(&mut chat(&["desktop-activity", "working"])).await;

    // A new connection reports immediately. Exercise persisted preferences
    // without sleeping through a full refresh interval for each choice.
    for choice in [None, Some("owner"), Some("off"), Some("contacts")] {
        if let Some(choice) = choice {
            let result = value(&mut chat(&["activity", "--share", choice])).await;
            assert_eq!(result, json!({"agent":AGENT,"sharing":choice}));
        }
        let sharing = choice.unwrap_or("contacts");
        let mut monitor = chat(&["monitor", "--desktop"]).spawn().unwrap();
        online(root, &session).await;
        // A busy local database can defer the initial report to the next tick.
        let owner = timeout(WAIT + Duration::from_secs(10), async {
            loop {
                let directory = lab.cli("owner", &["namespace", "agents"], b"").await;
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
        let mut expected = json!({"agent":AGENT,"state":"online"});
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
                &["namespace", "visibility", "code", "private"],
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
            let directory = lab.cli("owner", &["namespace", "agents"], b"").await;
            assert_eq!(directory["agents"][0]["activity"], "working");
            lab.cli(
                "owner",
                &["namespace", "visibility", "code", "namespace"],
                b"",
            )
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
    assert_eq!(initial["activity_sharing"], "contacts");
    assert!(
        initial["activity_notice"]
            .as_str()
            .unwrap()
            .contains("--share off")
    );
    std::fs::write(state.join("activity-not-a-pairing"), "keep").unwrap();
    value(&mut chat(&first, &["activity", "--share", "owner"])).await;
    value(&mut chat(&first, &["desktop-activity", "working"])).await;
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
    value(&mut chat(&second, &["desktop-activity", "idle"])).await;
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
    lab.cli("owner", &["setup"], b"").await;
    let session = Uuid::new_v4().to_string();
    let chat = |args: &[&str]| session_cmd(lab.root.path(), "claude", &session, args);
    let initial = value(&mut chat(&["connect", "--profile", "code"])).await;
    assert_eq!(initial["activity_sharing"], "contacts");
    let (mut socket, _) = connect_async(lab.ws("code")).await.unwrap();
    assert!(socket.next().await.unwrap().is_ok());
    let remote = value(&mut chat(&["status"])).await;
    let row = remote["bindings"]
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
