use super::*;
use tempfile::NamedTempFile;

const TENANT: &str = "http://127.0.0.1:8123/t/0123456789abcdef0123456789abcdef";

fn profile_file() -> (NamedTempFile, Client) {
    let file = NamedTempFile::new().unwrap();
    serde_json::to_writer(
        file.as_file(),
        &json!({"url":TENANT, "token":suprowire::new_token().unwrap()}),
    )
    .unwrap();
    let client = profile::load(file.path()).unwrap();
    (file, client)
}

#[test]
fn direct_owner_proof_stops_after_a_move_even_when_the_credential_is_unchanged() {
    let (file, client) = profile_file();
    let conn = Connection::open_in_memory().unwrap();
    for schema in [
        include_str!("../bindings.sql"),
        include_str!("../pairing.sql"),
        include_str!("../chat.sql"),
        include_str!("work.sql"),
    ] {
        conn.execute_batch(schema).unwrap();
    }
    conn.execute(
        "INSERT INTO bindings VALUES('project','codex','first',?1,?2,'team',
         'alice/team/code','before','online',?3,11,23,'private','manual')",
        params![
            file.path().to_str(),
            TENANT,
            fingerprint(&json!(client.token))
        ],
    )
    .unwrap();
    let source = work::by_generation(&conn, "before")
        .unwrap()
        .client()
        .unwrap();
    let expected = source.paired.as_ref().unwrap();
    verify_direct_source(&conn, &client, expected).unwrap();
    conn.execute(
        "UPDATE bindings SET session='other', generation='after'",
        [],
    )
    .unwrap();
    assert!(verify_direct_source(&conn, &client, expected).is_err());
}

#[test]
fn owner_rename_keeps_the_chat_and_requires_the_original_cloud_binding() {
    let (file, client) = profile_file();
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(include_str!("../bindings.sql")).unwrap();
    let mut binding = Binding {
        host: Host::Codex,
        session: "session".into(),
        profile: file.path().into(),
        generation: "generation".into(),
        agent: "alice/team/review".into(),
        origin: TENANT.into(),
        namespace: "team".into(),
        credential: fingerprint(&json!(client.token)),
        namespace_id: Some(11),
        agent_id: Some(23),
        paused: false,
        reporting: false,
    };
    conn.execute(
        "INSERT INTO bindings VALUES('project','codex','session',?1,?2,'team',?3,
         'generation','online',?4,11,23,'private','manual')",
        params![
            file.path().to_str(),
            TENANT,
            binding.agent,
            binding.credential
        ],
    )
    .unwrap();
    let valid = json!({"namespace":"team","agent":"alex/team/review","namespace_id":11,
        "agent_id":23,"visibility":"private","previous_owner":"alice"});
    for (field, wrong) in [
        ("previous_owner", Value::Null),
        ("previous_owner", json!("bob")),
        ("agent_id", json!(10)),
        ("namespace_id", json!(10)),
    ] {
        let mut bad = valid.clone();
        bad[field] = wrong;
        assert!(binding.refresh_in(&mut conn, &bad).is_err());
    }
    binding.agent_id = None;
    assert!(binding.refresh_in(&mut conn, &valid).is_err());
    binding.agent_id = Some(23);
    binding.namespace_id = None;
    assert!(binding.refresh_in(&mut conn, &valid).is_err());
    binding.namespace_id = Some(11);
    let credential = std::mem::take(&mut binding.credential);
    assert!(binding.refresh_in(&mut conn, &valid).is_err());
    binding.credential = credential;
    assert!(!confirms_owner_rename(
        "https://example.org/t/0123456789abcdef0123456789abcdef",
        "alice",
        &valid
    ));
    binding.refresh_in(&mut conn, &valid).unwrap();
    // A reply from a concurrent pre-move refresh cannot revert the new owner.
    let mut stale = valid;
    stale["agent"] = json!("alice/team/old");
    assert!(binding.refresh_in(&mut conn, &stale).is_err());
    assert!(
        conn.prepare(
            "SELECT 1 FROM bindings WHERE agent='alex/team/review'
        AND generation='generation' AND session='session' AND credential=? AND state='online'"
        )
        .unwrap()
        .exists([binding.credential])
        .unwrap()
    );
}

#[test]
fn owner_rename_requires_an_enrolled_account_and_never_overwrites_a_new_setup() {
    let (file, client) = profile_file();
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(include_str!("../accounts.sql")).unwrap();
    let mut account = AccountSnapshot {
        origin: TENANT.into(),
        namespace: "team".into(),
        username: "alice".into(),
        namespace_id: Some(11),
        path: file.path().to_str().unwrap().into(),
        owner_profile: true,
    };
    conn.execute(
        "INSERT INTO accounts VALUES('team',?,'alice','replacement',NULL,NULL,1,11)",
        [TENANT],
    )
    .unwrap();
    let info = json!({"owner":"alex","previous_owner":"alice","namespace":"team","namespace_id":11,"role":"member"});
    account.refresh(&conn, &client, &info).unwrap();
    assert_eq!(
        conn.execute(
            "UPDATE accounts SET owner=? WHERE username='alice'",
            [&account.path]
        )
        .unwrap(),
        1
    );
    let (_, other) = profile_file();
    assert!(account.refresh(&conn, &other, &info).is_err());
    for prior in [None, Some(12)] {
        account.namespace_id = prior;
        assert!(account.refresh(&conn, &client, &info).is_err());
    }
    account.namespace_id = Some(11);
    let mut bad = info.clone();
    bad["previous_owner"] = Value::Null;
    assert!(account.refresh(&conn, &client, &bad).is_err());
    account.refresh(&conn, &client, &info).unwrap();
    assert!(
        conn.prepare("SELECT 1 FROM accounts WHERE username='alex' AND owner=? AND preferred=1")
            .unwrap()
            .exists([&account.path])
            .unwrap()
    );
}

#[test]
fn supervisor_defers_only_local_sqlite_lock_errors() {
    use rusqlite::ffi;
    let mut busy = Contention::default();
    let failure = |code| {
        Error::from(rusqlite::Error::SqliteFailure(
            ffi::Error::new(code),
            Some("private text".to_owned()),
        ))
    };
    for code in [
        ffi::SQLITE_BUSY,
        ffi::SQLITE_BUSY_SNAPSHOT,
        ffi::SQLITE_LOCKED_SHAREDCACHE,
    ] {
        let error = failure(code);
        assert_eq!(error.code, "storage_unavailable");
        assert_eq!(error.to_string(), "Storage temporarily unavailable.");
        assert!(!format!("{error:?}").contains("private text"));
        assert_eq!(error.sqlite.unwrap().extended_code.get(), code);
        assert!(busy.check::<()>("test", Err(error)).unwrap().is_none());
    }
    for error in [
        failure(ffi::SQLITE_CORRUPT),
        failure(ffi::SQLITE_IOERR),
        Error::new(503, "storage_unavailable", "SQLITE_BUSY"),
        Error::from(rusqlite::Error::QueryReturnedNoRows),
    ] {
        assert!(busy.check::<()>("test", Err(error)).is_err());
    }
    assert_eq!(busy.check("test", Ok(42)).unwrap(), Some(42));
}

#[test]
fn receiver_scan_recovers_after_a_real_sqlite_lock() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bindings.db");
    let writer = files::database(&path, files::Database::Receiver).unwrap();
    for schema in [
        include_str!("../bindings.sql"),
        include_str!("../pairing.sql"),
        include_str!("../chat.sql"),
        include_str!("work.sql"),
    ] {
        writer.execute_batch(schema).unwrap();
    }
    writer
        .execute(
            "INSERT INTO bindings VALUES('project','codex','first','profile','server','team',
         'alice/team/code','before','online','abc',11,23,'private','manual')",
            [],
        )
        .unwrap();
    let conn = files::database(&path, files::Database::Receiver).unwrap();
    conn.busy_timeout(Duration::ZERO).unwrap();
    let mut busy = Contention::default();
    let scan = || active_bindings(&conn, Host::Codex, None);
    assert_eq!(scan().unwrap().len(), 1);
    writer.execute_batch("BEGIN EXCLUSIVE").unwrap();
    assert!(busy.check("scan", scan()).unwrap().is_none());
    writer.execute_batch("ROLLBACK").unwrap();
    let result = busy.check("scan", scan()).unwrap().unwrap();
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].generation, "before");
}

#[test]
fn bindings_switch_to_wal_without_waiting_for_another_reader() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bindings.db");
    let mode = |conn: &Connection| {
        conn.query_row("PRAGMA journal_mode", [], |r| r.get::<_, String>(0))
            .unwrap()
    };
    let reader = files::database(&path, files::Database::Receiver).unwrap();
    reader
        .execute_batch("CREATE TABLE t(x); INSERT INTO t VALUES(1);")
        .unwrap();
    assert_eq!(mode(&reader), "delete");
    // An open read transaction prevents the switch. It must not block.
    reader.execute_batch("BEGIN").unwrap();
    reader
        .query_row("SELECT x FROM t", [], |r| r.get::<_, i64>(0))
        .unwrap();
    let conn = files::database(&path, files::Database::Receiver).unwrap();
    let started = std::time::Instant::now();
    assert_eq!(journal(&conn, "wal"), Some(false));
    assert!(started.elapsed() < Duration::from_secs(1));
    assert_eq!(mode(&conn), "delete");
    reader.execute_batch("COMMIT").unwrap();
    assert_eq!(journal(&conn, "wal"), Some(true));
    assert_eq!(mode(&conn), "wal");
    // The mode persists for every later connection, including older clients.
    drop(conn);
    let later = files::database(&path, files::Database::Receiver).unwrap();
    assert_eq!(mode(&later), "wal");
    assert_eq!(journal(&later, "wal"), Some(true));
    assert_eq!(mode(&later), "wal");
    // An explicit rollback journal reports when another reader prevents it.
    let reader = files::database(&path, files::Database::Receiver).unwrap();
    reader.execute_batch("BEGIN").unwrap();
    reader
        .query_row("SELECT x FROM t", [], |r| r.get::<_, i64>(0))
        .unwrap();
    assert_eq!(journal(&later, "delete"), Some(false));
    assert_eq!(mode(&later), "wal");
    drop(reader);
    // The opt-out returns to a rollback journal once no one else reads.
    assert_eq!(journal(&later, "delete"), Some(true));
    assert_eq!(mode(&later), "delete");
    // An exclusive lock hides the mode. That is unknown, not WAL.
    let writer = files::database(&path, files::Database::Receiver).unwrap();
    writer.execute_batch("BEGIN EXCLUSIVE").unwrap();
    let blocked = files::database(&path, files::Database::Receiver).unwrap();
    assert_eq!(journal(&blocked, "delete"), None);
    writer.execute_batch("ROLLBACK").unwrap();
    assert_eq!(journal(&blocked, "delete"), Some(true));
}

#[tokio::test]
async fn only_local_lock_contention_is_retried() {
    use rusqlite::ffi;
    let failure = |code| Error::from(rusqlite::Error::SqliteFailure(ffi::Error::new(code), None));
    for code in [
        ffi::SQLITE_BUSY,
        ffi::SQLITE_LOCKED,
        ffi::SQLITE_BUSY_SNAPSHOT,
    ] {
        assert!(busy(&failure(code)));
        // Busy twice, then free: the step runs three times and succeeds.
        let mut calls = 0;
        let result = when_free_after(&[1, 1, 1], || {
            calls += 1;
            if calls < 3 {
                Err(failure(code))
            } else {
                Ok(calls)
            }
        })
        .await;
        assert_eq!(result.unwrap(), 3);
        // Still busy after every retry: the last busy error is returned.
        let mut calls = 0;
        let result: Result<()> = when_free_after(&[1, 1], || {
            calls += 1;
            Err(failure(code))
        })
        .await;
        assert!(busy(&result.unwrap_err()));
        assert_eq!(calls, 3);
    }
    // A remote storage error, corruption or any other failure runs once.
    for error in [
        Error::new(
            503,
            "storage_unavailable",
            "Storage temporarily unavailable.",
        ),
        failure(ffi::SQLITE_CORRUPT),
        failure(ffi::SQLITE_IOERR),
        Error::from(rusqlite::Error::QueryReturnedNoRows),
    ] {
        assert!(!busy(&error));
        let mut calls = 0;
        let mut error = Some(error);
        let result: Result<()> = when_free_after(&[1, 1], || {
            calls += 1;
            Err(error.take().unwrap())
        })
        .await;
        assert!(result.is_err());
        assert_eq!(calls, 1);
    }
}

#[test]
fn only_sealed_mail_between_one_owners_addresses_is_their_own_request() {
    let mail = |sender: &str, recipient: &str, sealed: bool| json!({"sealed":sealed,"sender":sender,"recipient":recipient});
    assert!(own_agent(&mail(
        "alice/team/code",
        "alice/team/review",
        true
    )));
    assert!(own_agent(&mail("alice/code", "alice/shop/review", true)));
    assert!(!own_agent(&mail(
        "bob/team/code",
        "alice/team/review",
        true
    )));
    assert!(!own_agent(&mail(
        "alice/team/code",
        "alice/team/review",
        false
    )));
    assert!(!own_agent(&mail(
        "alice/team/code",
        "alice/team/code",
        true
    )));
    assert!(!own_agent(
        &json!({"sealed":true,"recipient":"alice/team/review"})
    ));
}

#[test]
fn attempts_with_one_key_share_a_place_and_a_sent_reply_keeps_it() {
    // Two connections to one file stand for two CLI processes.
    let file = NamedTempFile::new().unwrap();
    let open = || {
        let conn = Connection::open(file.path()).unwrap();
        conn.busy_timeout(Duration::from_secs(3)).unwrap();
        conn
    };
    let (mut one, mut two) = (open(), open());
    one.execute_batch(include_str!("replies.sql")).unwrap();
    let place = |key: &str| Place {
        sender: vec![1],
        tid: "thread".into(),
        key: key.into(),
        taken: false,
    };
    let places = |conn: &Connection| {
        conn.query_row("SELECT count(*) FROM reply_budget", [], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap()
    };

    // A takes the place, B shares it and sends the reply, then A fails
    // locally. The reply keeps its place.
    let a = place("same").take(&mut one, "").unwrap();
    let b = place("same").take(&mut two, "").unwrap();
    assert!(a.taken && !b.taken);
    b.keep(&two).unwrap();
    assert_eq!(a.give_back(&one).unwrap(), 0);
    assert_eq!(places(&one), 1);

    // A fails first and gives the place back. B's reply takes it again.
    one.execute("DELETE FROM reply_budget", []).unwrap();
    let a = place("same").take(&mut one, "").unwrap();
    let b = place("same").take(&mut two, "").unwrap();
    assert_eq!(a.give_back(&one).unwrap(), 1);
    assert_eq!(places(&two), 0);
    b.keep(&two).unwrap();
    assert_eq!(places(&one), 1);

    // A lone attempt that sent nothing gives its place back. An attempt that
    // shared a place never does.
    one.execute("DELETE FROM reply_budget", []).unwrap();
    let a = place("same").take(&mut one, "").unwrap();
    let b = place("same").take(&mut two, "").unwrap();
    assert_eq!(b.give_back(&two).unwrap(), 0);
    assert_eq!(a.give_back(&one).unwrap(), 1);
    assert_eq!(places(&one), 0);

    // Six different replies fill the budget. A retry of one of them still
    // passes, a seventh reply does not.
    for key in ["1", "2", "3", "4", "5", "6"] {
        place(key).take(&mut one, "").unwrap().keep(&one).unwrap();
    }
    assert!(!place("6").take(&mut two, "").unwrap().taken);
    let error = place("7").take(&mut two, "Wait.").err().unwrap();
    assert_eq!(error.code, "loop_guard");
    assert!(error.message.ends_with("ten minutes. Wait."));
    assert_eq!(places(&one), 6);
}
