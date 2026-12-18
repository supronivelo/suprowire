use super::*;
use suprowire::files::{Database, database};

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
async fn a_write_lock_keeps_the_same_receiver_and_resumes_delivery() {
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
    tokio::time::sleep(Duration::from_millis(4500)).await;
    let guard = fs::File::open(root.join(format!("state/codex-{session}.lock"))).unwrap();
    assert!(matches!(
        guard.try_lock_shared(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    assert!(daemon.try_wait().unwrap().is_none());
    db.execute_batch("COMMIT").unwrap();
    delivered(root, &session, mid).await;
    receipt(&lab, "review", mid).await;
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
