use super::*;
use suprowire::files::{Database, database};

#[tokio::test]
async fn a_fresh_standalone_receiver_gets_previously_delivered_unread_mail() {
    use std::os::unix::fs::PermissionsExt;
    let lab = Lab::new().await;
    let root = lab.root.path();
    let message = lab.send("still unread").await;
    let mid = message["id"].as_str().unwrap();
    lab.post(
        "suprowire_delivered",
        &lab.key("review"),
        &json!({"message_id": mid}).to_string(),
        &[],
        200,
    )
    .await;
    assert!(receipt(&lab, "code", mid).await["read_at"].is_null());
    let session = Uuid::new_v4().to_string();
    codex_origin(root, &session, "cli", "codex-tui");
    let stub = root.join("codex");
    fs::write(&stub, "#!/bin/sh\necho \"$5\" > captured\n").unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o700)).unwrap();
    let mut receiver = lab
        .cmd(
            "review",
            &[
                "internal",
                "receive",
                "--thread",
                &session,
                "--state-dir",
                "fresh",
            ],
        )
        .env("PATH", root)
        .spawn()
        .unwrap();
    timeout(WAIT, async {
        while !fs::read_to_string(root.join("captured")).is_ok_and(|s| s.contains(mid)) {
            assert!(receiver.try_wait().unwrap().is_none());
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .expect("unread mail was skipped in a fresh state directory");
}

async fn wait_for_contention(daemon: &mut Child, stage: &str) {
    let mut lines = BufReader::new(daemon.stderr.as_mut().unwrap()).lines();
    timeout(WAIT, async {
        while let Some(line) = lines.next_line().await.unwrap() {
            if line.contains("SQLITE_BUSY") {
                assert!(line.contains(stage), "{line}");
                return;
            }
        }
        panic!("Supervisor exited during lock contention");
    })
    .await
    .expect("Missing SQLite contention diagnostic");
    assert!(daemon.try_wait().unwrap().is_none());
}

// Before any other client opens the database, a connection in exclusive
// locking mode keeps every later client out, readers included, until it
// closes. This also holds once the database uses WAL.
fn lock_out(path: &Path) -> rusqlite::Connection {
    let db = database(path, Database::Receiver).unwrap();
    db.execute_batch(
        "PRAGMA locking_mode=EXCLUSIVE; BEGIN EXCLUSIVE; CREATE TABLE IF NOT EXISTS lock_out(x); COMMIT;",
    )
    .unwrap();
    db
}

// Block the first mailbox's checkpoints through two arrivals and a crash.
// The second mailbox uses the same daemon and bindings.db.
#[tokio::test]
async fn a_slow_ledger_does_not_block_another_mailbox_or_replay_a_burst() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let slow = Uuid::new_v4().to_string();
    let fast = Uuid::new_v4().to_string();
    lab.cli(
        "owner",
        &["internal", "register", "fast", "--out", "fast"],
        b"",
    )
    .await;
    for (session, profile) in [(&slow, "code"), (&fast, "fast")] {
        value(&mut session_cmd(
            root,
            "codex",
            session,
            &["connect", "--profile", profile],
        ))
        .await;
    }
    let _reader = codex_reader(root, &[&slow, &fast]).await;
    let mut daemon = fake_codex(root);
    online(root, &slow).await;
    online(root, &fast).await;

    let bindings = database(&root.join("state/bindings.db"), Database::Receiver).unwrap();
    let (origin, agent): (String, i64) = bindings
        .query_row(
            "SELECT origin,agent_id FROM bindings WHERE session=?",
            [&slow],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    let path = root
        .join("state")
        .join(suprowire::fingerprint(&json!([origin, agent])))
        .with_extension("db");
    let ledger = database(&path, Database::Receiver).unwrap();
    ledger.execute_batch("BEGIN IMMEDIATE").unwrap();
    let first = lab
        .cli("review", &["send", "code", "--body", "one"], b"")
        .await;
    let first = first["message"]["id"].as_str().unwrap();
    timeout(WAIT, async {
        while assigned_code(root, first).is_none() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    // The slow writer has a five second busy timeout. An event loop blocked
    // inside that call cannot service the other socket within this deadline.
    let next = lab
        .cli("review", &["send", "code", "--body", "two"], b"")
        .await;
    let next = next["message"]["id"].as_str().unwrap();
    let other = lab
        .cli("review", &["send", "fast", "--body", "independent"], b"")
        .await;
    let other = other["message"]["id"].as_str().unwrap();
    timeout(Duration::from_secs(3), delivered(root, &fast, other))
        .await
        .expect("one blocked SQLite writer stalled an unrelated socket");
    let log = timeout(Duration::from_secs(3), delivered(root, &slow, next))
        .await
        .expect("delivery waited for the blocked checkpoint");
    for mid in [first, next] {
        assert_eq!(
            log.matches(&format!("  {}\n", notice_code(root, mid)))
                .count(),
            1
        );
        receipt(&lab, "review", mid).await;
    }
    assert!(log.find("one").unwrap() < log.find("two").unwrap());
    // Simulate process death before a single local checkpoint. Both
    // notifications already have confirmed server receipts, neither was read.
    daemon.kill().await.unwrap();
    assert_eq!(
        ledger
            .query_row("SELECT cursor FROM progress", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    let _restarted = fake_codex(root);
    online(root, &slow).await;
    let last = lab
        .cli("review", &["send", "code", "--body", "three"], b"")
        .await;
    let after = delivered(root, &slow, last["message"]["id"].as_str().unwrap()).await;
    assert!(after.starts_with(&log));
    assert_eq!(after.matches(" · SuproWire").count(), 3, "{after}");
    ledger.execute_batch("ROLLBACK").unwrap();
    // The background writer catches up with the newest position once free.
    timeout(WAIT, async {
        while ledger
            .query_row("SELECT cursor FROM progress", [], |r| r.get::<_, i64>(0))
            .unwrap()
            != last["message"]["sequence"].as_i64().unwrap()
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn closing_a_second_connection_preserves_process_locks_and_daemon_retries_startup() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    value(command(CLI, root).args(["status", "--diagnostic"])).await;
    let path = root.join("state/bindings.db");
    let db = lock_out(&path);
    // Closing a non-SQLite descriptor for this inode would silently drop
    // this process's Unix locks and allow the daemon process to start early.
    drop(database(&path, Database::Receiver).unwrap());
    let mut daemon = fake_codex(root);
    wait_for_contention(&mut daemon, "open bindings").await;
    drop(db);
    timeout(WAIT, async {
        while !root.join("state/daemon.lock").exists() {
            assert!(daemon.try_wait().unwrap().is_none());
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_bindings_writer_cannot_delay_direct_delivery() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let session = Uuid::new_v4().to_string();
    let _reader = codex_reader(root, &[&session]).await;
    let mut daemon = fake_codex(root);
    value(&mut session_cmd(
        root,
        "codex",
        &session,
        &["connect", "--profile", "code"],
    ))
    .await;
    online(root, &session).await;
    // In WAL mode readers continue while another process writes. Mail that
    // arrives during a write lock longer than one busy timeout still arrives.
    let db = database(&root.join("state/bindings.db"), Database::Receiver).unwrap();
    let mode: String = db
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
    db.execute_batch("BEGIN IMMEDIATE").unwrap();
    let result = lab
        .cli("review", &["send", "code", "--body", "one"], b"")
        .await;
    let mid = result["message"]["id"].as_str().unwrap();
    let next = lab
        .cli("review", &["send", "code", "--body", "two"], b"")
        .await;
    let second = next["message"]["id"].as_str().unwrap();
    timeout(Duration::from_secs(3), async {
        while !fs::read_to_string(root.join(format!("{session}.log")))
            .is_ok_and(|log| log.contains("one") && log.contains("two"))
        {
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .expect("host submission waited for bindings.db");
    assert!(assigned_code(root, mid).is_none());
    // The CLI has no XDG_RUNTIME_DIR. Another process must still be able
    // to open the very first notification before the lock is released.
    let log = fs::read_to_string(root.join(format!("{session}.log"))).unwrap();
    let code = log
        .split_whitespace()
        .find(|word| word.starts_with('#'))
        .unwrap();
    let incoming = |chat: &str, reference: &str| {
        session_cmd(root, "codex", chat, &["internal", "incoming", reference])
    };
    for reference in [code, mid] {
        let opened = value(&mut incoming(&session, reference)).await;
        assert_eq!(opened["message"]["id"], mid);
        assert_eq!(opened["message"]["body"], "one");
    }
    let other = Uuid::new_v4().to_string();
    assert!(
        !execute(&mut incoming(&other, code), b"")
            .await
            .status
            .success()
    );
    assert!(assigned_code(root, mid).is_none());
    for id in [mid, second] {
        receipt(&lab, "review", id).await;
    }
    tokio::time::sleep(Duration::from_millis(3500)).await;
    let guard = fs::File::open(root.join(format!("state/codex-{session}.lock"))).unwrap();
    assert!(matches!(
        guard.try_lock_shared(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    assert!(daemon.try_wait().unwrap().is_none());
    db.execute_batch("COMMIT").unwrap();
    assert_eq!(notice_code(root, mid), code);
    for id in [mid, second] {
        let log = delivered(root, &session, id).await;
        assert_eq!(
            log.matches(&format!("  {}\n", notice_code(root, id)))
                .count(),
            1
        );
        receipt(&lab, "review", id).await;
    }
    assert!(daemon.try_wait().unwrap().is_none());
}

// The switch to WAL is optional. With a rollback journal a reader blocks
// every writer and a writer blocks every reader of the running daemon.
#[tokio::test]
async fn cleanup_contention_in_rollback_mode_keeps_the_same_receiver_and_resumes_delivery() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    fs::write(root.join("rollback-journal"), b"").unwrap();
    value(command(CLI, root).args(["status", "--diagnostic"])).await;
    let path = root.join("state/bindings.db");
    let db = database(&path, Database::Receiver).unwrap();
    let mode: String = db
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mode, "delete");
    let session = Uuid::new_v4().to_string();
    let _reader = codex_reader(root, &[&session]).await;
    let mut daemon = fake_codex(root);
    value(&mut session_cmd(
        root,
        "codex",
        &session,
        &["connect", "--profile", "code"],
    ))
    .await;
    online(root, &session).await;
    db.execute_batch("BEGIN EXCLUSIVE").unwrap();
    wait_for_contention(&mut daemon, "queue cleanup").await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let guard = fs::File::open(root.join(format!("state/codex-{session}.lock"))).unwrap();
    assert!(matches!(
        guard.try_lock_shared(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    db.execute_batch("ROLLBACK").unwrap();
    let result = lab
        .cli("review", &["send", "code", "--body", "one"], b"")
        .await;
    let mid = result["message"]["id"].as_str().unwrap();
    delivered(root, &session, mid).await;
    receipt(&lab, "review", mid).await;
    assert!(daemon.try_wait().unwrap().is_none());
    let mode: String = db
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mode, "delete");
}

#[tokio::test]
async fn verified_mail_does_not_wait_for_the_history_cache() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let session = Uuid::new_v4().to_string();
    let _reader = codex_reader(root, &[&session]).await;
    let _daemon = fake_codex(root);
    value(&mut session_cmd(
        root,
        "codex",
        &session,
        &["connect", "--profile", "review"],
    ))
    .await;
    online(root, &session).await;
    // Establish the contact's pins, then stall the encrypted history cache.
    let known = lab.send("known contact").await;
    delivered(root, &session, known["id"].as_str().unwrap()).await;
    let file = root
        .join("state/keys")
        .join(suprowire::fingerprint(&json!([lab.url, lab.key("review")])))
        .with_extension("db");
    let vault = database(&file, Database::Private).unwrap();
    vault.execute_batch("BEGIN IMMEDIATE").unwrap();
    let first = lab.send("blocked history").await;
    let second = lab.send("still receiving").await;
    for message in [&first, &second] {
        let mid = message["id"].as_str().unwrap();
        timeout(Duration::from_secs(3), receipt(&lab, "code", mid))
            .await
            .expect("host handoff waited for the vault");
        assert!(
            !vault
                .prepare("SELECT 1 FROM authenticated WHERE id=?")
                .unwrap()
                .exists([mid])
                .unwrap()
        );
    }
    // An immediate response can overtake the ordered history writer.
    // It must install the mapping before recording a local read receipt.
    let id = first["id"].as_str().unwrap();
    assert!(assigned_code(root, id).is_none());
    let reply = session_cmd(
        root,
        "codex",
        &session,
        &["internal", "respond", id, "--ack-only"],
    )
    .spawn()
    .unwrap();
    timeout(Duration::from_secs(3), async {
        while assigned_code(root, id).is_none() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("reply waited for the pending metadata write");
    vault.execute_batch("ROLLBACK").unwrap();
    success(
        timeout(WAIT, reply.wait_with_output())
            .await
            .unwrap()
            .unwrap(),
    );
    let db = database(&root.join("state/bindings.db"), Database::Receiver).unwrap();
    assert!(
        db.prepare("SELECT 1 FROM notice_handoffs WHERE mid=? AND acknowledged=1")
            .unwrap()
            .exists([id])
            .unwrap()
    );
    for message in [&first, &second] {
        let mid = message["id"].as_str().unwrap();
        delivered(root, &session, mid).await;
        assert!(
            vault
                .prepare("SELECT 1 FROM authenticated WHERE id=?")
                .unwrap()
                .exists([mid])
                .unwrap()
        );
    }
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn shared_codex_can_open_an_in_flight_code_while_bindings_are_locked() {
    use std::os::unix::fs::PermissionsExt;
    let Ok(runtime) = tempfile::tempdir_in("/dev/shm") else {
        return;
    };
    fs::set_permissions(runtime.path(), fs::Permissions::from_mode(0o700)).unwrap();
    if rustix::fs::statfs(runtime.path()).unwrap().f_type != 0x0102_1994 {
        return;
    }
    let lab = Lab::new().await;
    let root = lab.root.path();
    let [session, other, submission] = std::array::from_fn(|_| Uuid::new_v4().to_string());
    codex_origin(root, &session, "vscode", "Codex Desktop");
    let chat = |session: &str, args: &[&str]| {
        let mut cmd = session_cmd(root, "codex", session, args);
        cmd.env("XDG_RUNTIME_DIR", runtime.path());
        cmd
    };
    value(&mut chat(&session, &["connect", "--profile", "review"])).await;
    let known = lab.send("establish the trusted contact").await;
    lab.cli("review", &["inbox"], b"").await;
    lab.cli("review", &["ack", known["id"].as_str().unwrap()], b"")
        .await;
    let _daemon = auto_resume::shared_command(root, &session, &submission)
        .env("XDG_RUNTIME_DIR", runtime.path())
        .spawn()
        .unwrap();
    timeout(WAIT, async {
        while value(&mut chat(&session, &["status", "--diagnostic"])).await["bindings"][0]["state"]
            != "online"
        {
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .unwrap();
    let db = database(&root.join("state/bindings.db"), Database::Receiver).unwrap();
    db.execute_batch("BEGIN IMMEDIATE").unwrap();
    let file = root
        .join("state/keys")
        .join(suprowire::fingerprint(&json!([lab.url, lab.key("review")])))
        .with_extension("db");
    let vault = database(&file, Database::Private).unwrap();
    vault.execute_batch("BEGIN IMMEDIATE").unwrap();
    let message = lab.send("available immediately").await;
    let mid = message["id"].as_str().unwrap();
    timeout(Duration::from_secs(3), receipt(&lab, "code", mid))
        .await
        .expect("shared queue waited for disk");
    let additions = fs::read_to_string(root.join("additions")).unwrap();
    let queued: Value = serde_json::from_str(additions.trim()).unwrap();
    let code = queued["params"]["input"][0]["text"]
        .as_str()
        .unwrap()
        .strip_prefix("SuproWire ✉ ")
        .unwrap();
    assert!(code.starts_with('#'));
    assert!(assigned_code(root, mid).is_none());
    let incoming = ["internal", "incoming", code];
    assert!(
        !execute(&mut chat(&other, &incoming), b"")
            .await
            .status
            .success()
    );
    assert_eq!(
        value(&mut chat(&session, &incoming)).await["message"]["id"],
        mid
    );
    vault.execute_batch("COMMIT").unwrap();
    db.execute_batch("COMMIT").unwrap();
    assert_eq!(notice_code(root, mid), code);
}
