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
        include_str!("desktop_chats.sql"),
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

thread_local! {
    static REPLIES_DB: std::cell::RefCell<Option<std::path::PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Each call opens its own connection, as separate CLI processes do.
fn replies_db() -> Result<Connection> {
    let path = REPLIES_DB.with(|path| path.borrow().clone()).unwrap();
    let conn = Connection::open(path)?;
    conn.busy_timeout(Duration::from_secs(3))?;
    Ok(conn)
}

#[test]
fn attempts_with_one_key_hold_one_place_until_the_last_one_ends() {
    let file = NamedTempFile::new().unwrap();
    REPLIES_DB.with(|path| *path.borrow_mut() = Some(file.path().to_owned()));
    replies_db()
        .unwrap()
        .execute_batch(include_str!("replies.sql"))
        .unwrap();
    let take = |key: &str| {
        Place {
            sender: vec![1],
            tid: "thread".into(),
            key: key.into(),
            holding: false,
            open: replies_db,
        }
        .take("Wait.")
    };
    let places = || {
        replies_db()
            .unwrap()
            .query_row("SELECT count(*) FROM reply_budget", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap()
    };
    let clear = || {
        replies_db()
            .unwrap()
            .execute("DELETE FROM reply_budget", [])
            .unwrap()
    };
    // Time passes for every place.
    let wait = |seconds: i64| {
        replies_db()
            .unwrap()
            .execute("UPDATE reply_budget SET at=at-?1, held=held-?1", [seconds])
            .unwrap()
    };
    let full = |error: Error| {
        assert_eq!(error.code, "loop_guard");
        assert!(error.message.ends_with("ten minutes. Wait."));
    };
    let fill = |keys: &[&str]| {
        for key in keys {
            take(key).unwrap().sent();
        }
    };

    // A takes the place and B shares it. B sends the reply, then A fails
    // locally. The reply keeps its place.
    let (a, b) = (take("same").unwrap(), take("same").unwrap());
    b.sent();
    a.free();
    assert_eq!(places(), 1);

    // Five places are full and A and B share the sixth. A fails first. The
    // place stays while B runs, so C with another key cannot take it.
    clear();
    fill(&["1", "2", "3", "4", "5"]);
    let (a, b) = (take("same").unwrap(), take("same").unwrap());
    a.free();
    full(take("other").err().unwrap());
    b.sent();
    assert_eq!(places(), 6);
    full(take("other").err().unwrap());
    // A retry of a sent reply still passes.
    take("same").unwrap().sent();
    assert_eq!(places(), 6);

    // When every attempt fails for certain, the place is free again.
    clear();
    fill(&["1", "2", "3", "4", "5"]);
    let (a, b) = (take("same").unwrap(), take("same").unwrap());
    b.free();
    a.free();
    assert_eq!(places(), 5);
    take("other").unwrap().sent();
    full(take("seventh").err().unwrap());

    // An attempt that ends without a result, such as a cancelled call, may
    // have sent its reply.
    clear();
    drop(take("cancelled").unwrap());
    let a = take("cancelled").unwrap();
    a.free();
    assert_eq!(places(), 1);

    // An uncertain failure keeps the place, a refusal by the server frees it.
    clear();
    let timeout = Error::new(504, "timeout", "x");
    let refused = Error::new(409, "conflict", "x");
    take("timeout").unwrap().failed(&timeout, true);
    take("refused").unwrap().failed(&refused, true);
    take("local").unwrap().failed(&timeout, false);
    assert_eq!(places(), 1);

    // A reply counts from when it was really sent. One timed out without
    // being delivered, and a retry 540 seconds later sends it. At 601
    // seconds it still counts, so only five others pass.
    clear();
    take("late").unwrap().failed(&timeout, true);
    wait(540);
    take("late").unwrap().accepted(&json!({"replayed": false}));
    wait(61);
    fill(&["1", "2", "3", "4", "5"]);
    full(take("other").err().unwrap());
    // Each uncertain end may be the one that sent it.
    clear();
    take("late").unwrap().failed(&timeout, true);
    wait(540);
    take("late").unwrap().failed(&timeout, true);
    wait(61);
    fill(&["1", "2", "3", "4", "5"]);
    full(take("other").err().unwrap());
    // A replay confirms an earlier send, which counted from its own end.
    clear();
    take("late").unwrap().failed(&timeout, true);
    wait(540);
    take("late").unwrap().accepted(&json!({"replayed": true}));
    wait(61);
    fill(&["1", "2", "3", "4", "5", "6"]);
    assert_eq!(places(), 6);
    // Without an earlier end, a replay counts from now.
    clear();
    std::mem::forget(take("crashed").unwrap());
    wait(540);
    take("crashed")
        .unwrap()
        .accepted(&json!({"replayed": true}));
    let age: i64 = replies_db()
        .unwrap()
        .query_row("SELECT unixepoch()-at FROM reply_budget", [], |r| r.get(0))
        .unwrap();
    assert!(age <= 1, "{age}");

    // An attempt that joins renews the place, even after the first one
    // stopped without a result. Each step keeps ten seconds from the hour,
    // so a second that passes during the test changes nothing.
    clear();
    std::mem::forget(take("stopped").unwrap());
    wait(3590);
    let joined = take("stopped").unwrap();
    wait(10);
    take("other").unwrap().sent();
    assert_eq!(places(), 2);
    joined.free();
    assert_eq!(places(), 2);
    // The stopped attempt then holds it for an hour from the last start.
    wait(3580);
    take("next").unwrap().sent();
    assert_eq!(places(), 2);
    wait(20);
    take("last").unwrap().sent();
    assert_eq!(places(), 2);
}

#[test]
fn a_closed_desktop_chat_is_opened_once_it_stays_closed_and_backs_off() {
    let conn = Connection::open_in_memory().unwrap();
    for schema in [
        include_str!("../bindings.sql"),
        include_str!("../pairing.sql"),
        include_str!("../chat.sql"),
        include_str!("work.sql"),
        include_str!("handoff.sql"),
        include_str!("desktop_chats.sql"),
    ] {
        conn.execute_batch(schema).unwrap();
    }
    conn.execute(
        "INSERT INTO bindings VALUES('project','claude','chat','profile','server','team',
         'alice/team/code','first','online','abc',11,23,'private','manual')",
        [],
    )
    .unwrap();
    let known = |session: &str| {
        conn.prepare("SELECT 1 FROM desktop_chats WHERE session=?")
            .unwrap()
            .exists([session])
            .unwrap()
    };
    assert!(wake::chat_id("local_d41a3ba9-db23-4861-aca4-4a68e2e1d696"));
    for bad in [
        "local_",
        "local_a b",
        "local_a&x=1",
        "d41a3ba9",
        &format!("local_{}", "a".repeat(65)),
    ] {
        assert!(!wake::chat_id(bad), "{bad}");
    }
    // Only a paired chat is remembered. A chat without a Desktop ID is not.
    assert!(!wake::remember(&conn, "other", "local_other").unwrap());
    assert!(wake::remember(&conn, "chat", "bad id").unwrap());
    assert!(!known("chat"));
    assert!(wake::remember(&conn, "chat", "local_one").unwrap());
    assert!(known("chat"));
    assert!(!known("other"));
    // A fixed clock. Nothing is due without mail.
    let t = 1_000_000;
    assert!(!wake::due(&conn, "chat", t).unwrap());
    assert_eq!(wake::claim(&conn, "chat", t + 99).unwrap(), None);
    conn.execute(
        "INSERT INTO notices(generation,mid,tid,seq,desktop_pending) VALUES('first','m','t',1,1)",
        [],
    )
    .unwrap();
    // The chat was just found closed. A reloading plugin is back in seconds.
    assert!(!wake::due(&conn, "chat", t).unwrap());
    assert!(!wake::due(&conn, "chat", t + 14).unwrap());
    assert_eq!(wake::claim(&conn, "chat", t + 14).unwrap(), None);
    let chat = |now| {
        wake::claim(&conn, "chat", now)
            .unwrap()
            .map(|attempt| attempt.chat)
    };
    assert!(wake::due(&conn, "chat", t + 15).unwrap());
    assert_eq!(chat(t + 15).as_deref(), Some("local_one"));
    // Then after 2 and 4 minutes, and no more.
    let mut opened = t + 15;
    for minutes in [2, 4] {
        let next = opened + minutes * 60;
        assert!(!wake::due(&conn, "chat", next - 1).unwrap(), "{minutes}");
        assert_eq!(chat(next - 1), None);
        assert!(wake::due(&conn, "chat", next).unwrap());
        assert_eq!(chat(next).as_deref(), Some("local_one"));
        opened = next;
    }
    assert!(!wake::due(&conn, "chat", opened + 86_400).unwrap());
    assert_eq!(chat(opened + 86_400), None);
    // The last attempt has a minute to start the chat before status asks.
    assert!(!wake::given_up(&conn, "chat", opened + 59).unwrap());
    assert!(wake::given_up(&conn, "chat", opened + 60).unwrap());
    // The chat ran again with another ID. Its next close starts over.
    assert!(wake::remember(&conn, "chat", "local_two").unwrap());
    assert!(!wake::given_up(&conn, "chat", opened + 60).unwrap());
    let t = t + 100_000;
    assert!(!wake::due(&conn, "chat", t).unwrap());
    // A monitor that started after the check wins over the attempt.
    assert!(wake::due(&conn, "chat", t + 15).unwrap());
    assert!(wake::remember(&conn, "chat", "local_three").unwrap());
    assert_eq!(chat(t + 15), None);
    assert!(!wake::due(&conn, "chat", t + 20).unwrap());
    // The attempt returns the chat's current ID.
    assert!(wake::due(&conn, "chat", t + 35).unwrap());
    conn.execute("UPDATE desktop_chats SET chat='local_four'", [])
        .unwrap();
    let attempt = wake::claim(&conn, "chat", t + 35).unwrap().unwrap();
    assert_eq!(
        attempt,
        wake::Attempt {
            session: "chat".into(),
            chat: "local_four".into(),
            opened: t + 35,
            tries: 1,
        }
    );
    // An opener that fails ends the attempts until the chat runs again.
    // Only the attempt it belongs to counts.
    wake::failed(
        &conn,
        &wake::Attempt {
            chat: "local_other".into(),
            ..attempt.clone()
        },
    )
    .unwrap();
    assert!(!wake::given_up(&conn, "chat", t + 36).unwrap());
    wake::failed(&conn, &attempt).unwrap();
    assert!(wake::given_up(&conn, "chat", t + 36).unwrap());
    // A late failure after the same chat ran again keeps its fresh start.
    assert!(wake::remember(&conn, "chat", "local_four").unwrap());
    assert!(!wake::due(&conn, "chat", t + 200).unwrap());
    let attempt = wake::claim(&conn, "chat", t + 215).unwrap().unwrap();
    assert!(wake::remember(&conn, "chat", "local_four").unwrap());
    wake::failed(&conn, &attempt).unwrap();
    assert!(!wake::given_up(&conn, "chat", t + 1_000).unwrap());
    assert!(!wake::due(&conn, "chat", t + 1_000).unwrap());
    assert!(wake::due(&conn, "chat", t + 1_015).unwrap());
    // Paused, acknowledged and answered mail does not open the chat.
    let ready = |conn: &Connection, now| {
        wake::remember(conn, "chat", "local_two").unwrap();
        assert!(!wake::due(conn, "chat", now).unwrap());
        assert!(wake::due(conn, "chat", now + 15).unwrap());
    };
    let t = t + 100_000;
    ready(&conn, t);
    conn.execute_batch(
        "INSERT INTO chat_state(generation,paused_until) VALUES('first',unixepoch()+60)
         ON CONFLICT(generation) DO UPDATE SET paused_until=excluded.paused_until",
    )
    .unwrap();
    assert_eq!(wake::claim(&conn, "chat", t + 15).unwrap(), None);
    assert!(!wake::given_up(&conn, "chat", t + 100).unwrap());
    conn.execute("UPDATE chat_state SET paused_until=NULL", [])
        .unwrap();
    ready(&conn, t + 100);
    conn.execute(
        "INSERT INTO notice_handoffs(generation,mid,host,session,acknowledged)
         VALUES('first','m','claude','chat',1)",
        [],
    )
    .unwrap();
    assert_eq!(wake::claim(&conn, "chat", t + 115).unwrap(), None);
    conn.execute("DELETE FROM notice_handoffs", []).unwrap();
    ready(&conn, t + 200);
    // The chat took the mail and answered it without an acknowledgement.
    conn.execute(
        "UPDATE notices SET desktop_pending=0, answered=unixepoch()",
        [],
    )
    .unwrap();
    assert_eq!(wake::claim(&conn, "chat", t + 215).unwrap(), None);
    conn.execute("UPDATE notices SET desktop_pending=1, answered=NULL", [])
        .unwrap();
    // A terminal took the session over. With or without its old Desktop row,
    // the chat is not opened.
    ready(&conn, t + 300);
    conn.execute(
        "INSERT INTO chat_state(generation,route) VALUES('first','monitor_unverified')
         ON CONFLICT(generation) DO UPDATE SET route=excluded.route",
        [],
    )
    .unwrap();
    assert!(!wake::due(&conn, "chat", t + 315).unwrap());
    assert_eq!(wake::claim(&conn, "chat", t + 315).unwrap(), None);
    wake::forget(&conn, "chat").unwrap();
    assert!(!known("chat"));
    conn.execute("UPDATE chat_state SET route='desktop_ready'", [])
        .unwrap();
    // A chat whose pairing ended is forgotten at the next remember.
    assert!(wake::remember(&conn, "chat", "local_two").unwrap());
    conn.execute(
        "INSERT INTO bindings VALUES('project','claude','next','profile','server','team',
         'alice/team/next','second','online','abc',12,23,'private','manual')",
        [],
    )
    .unwrap();
    conn.execute("DELETE FROM bindings WHERE generation='first'", [])
        .unwrap();
    assert!(wake::remember(&conn, "next", "local_three").unwrap());
    assert!(!known("chat"));
    assert!(known("next"));
}

#[tokio::test]
async fn idle_time_is_read_again_before_each_open() {
    use std::{cell::Cell, time::Duration};
    // Counts the reads that really happen.
    let reads = &Cell::new(0);
    let read = |seconds: u64| async move {
        reads.set(reads.get() + 1);
        Some(Duration::from_secs(seconds))
    };
    let mut presence = wake::Presence::default();
    // Chat A opens after three idle minutes. The person comes back, and
    // chat B, due a moment later, waits.
    assert!(presence.check(read(185)).await);
    assert!(!presence.check(read(2)).await);
    // A person at the computer is remembered for ten seconds.
    assert!(!presence.check(read(999)).await);
    assert_eq!(reads.get(), 2);
    // Where the system does not report idle time, the chat opens at once.
    let mut unknown = wake::Presence::default();
    assert!(unknown.check(async { None }).await);
}

#[test]
fn idle_time_is_read_only_where_the_system_reports_it() {
    use std::time::Duration;
    let ioreg = r#"+-o IOHIDSystem  <class IOHIDSystem>
    {
      "HIDIdleTime" = 181000000000
    }"#;
    assert_eq!(wake::hid_idle(ioreg), Some(Duration::from_secs(181)));
    assert_eq!(wake::hid_idle("+-o IOHIDSystem"), None);
    assert_eq!(wake::hid_idle("\"HIDIdleTime\" = soon"), None);
    let now = 2_000_000_000;
    let since = (now - 200) * 1_000_000;
    assert_eq!(
        wake::logind_idle(&format!("IdleHint=yes\nIdleSinceHint={since}\n"), now),
        Some(Duration::from_secs(200))
    );
    assert_eq!(
        wake::logind_idle(&format!("IdleHint=no\nIdleSinceHint={since}\n"), now),
        Some(Duration::ZERO)
    );
    // A desktop that never reported idleness.
    assert_eq!(
        wake::logind_idle("IdleHint=no\nIdleSinceHint=0\n", now),
        None
    );
    assert_eq!(wake::logind_idle("", now), None);
}

#[tokio::test]
async fn a_mac_reads_input_last() {
    use std::{cell::Cell, time::Duration};
    let secs = Duration::from_secs;
    // Each input read returns the next of these idle times.
    let input = |times: &'static [u64]| {
        let next = Cell::new(0);
        move || {
            let time = times.get(next.get()).map(|s| secs(*s));
            next.set(next.get() + 1);
            async move { time }
        }
    };
    // Counts the display readings.
    let read = &Cell::new(0);
    let display = |held: bool| async move {
        read.set(read.get() + 1);
        held
    };
    // Idle for 183 seconds, then the person comes back while the display is
    // read. The second input reading counts, and nothing opens.
    assert_eq!(
        wake::watched_idle(input(&[183, 2]), display(false)).await,
        Some(secs(2))
    );
    let mut presence = wake::Presence::default();
    assert!(
        !presence
            .check(wake::watched_idle(input(&[183, 2]), display(false)))
            .await
    );
    // Still away after the display: the chat opens.
    assert_eq!(
        wake::watched_idle(input(&[183, 185]), display(false)).await,
        Some(secs(185))
    );
    // A display kept awake means someone is watching.
    assert_eq!(
        wake::watched_idle(input(&[183, 185]), display(true)).await,
        Some(Duration::ZERO)
    );
    // Input lost after the display waits for the next check.
    assert_eq!(
        wake::watched_idle(input(&[183]), display(false)).await,
        Some(Duration::ZERO)
    );
    assert_eq!(read.get(), 5);
    // Recent input needs no display reading. No input at all is unknown.
    assert_eq!(
        wake::watched_idle(input(&[20]), display(true)).await,
        Some(secs(20))
    );
    assert_eq!(wake::watched_idle(input(&[]), display(true)).await, None);
    assert_eq!(read.get(), 5);
}

#[test]
fn only_a_display_kept_awake_counts_as_someone_watching() {
    let assertions = |display: u32| {
        format!(
            "2026-12-19 19:42:00 +0100\nAssertion status system-wide:\n   BackgroundTask                 0\n   UserIsActive                   1\n   PreventUserIdleDisplaySleep    {display}\n   PreventUserIdleSystemSleep     1\nListed by owning process:\n   pid 120(powerd): [0x0000000100000001] 626:00:00 PreventUserIdleDisplaySleep named: \"x\"\n"
        )
    };
    assert!(wake::display_held(&assertions(1)));
    // A Mac with nobody at it: powerd and apps hold the other assertions.
    assert!(!wake::display_held(&assertions(0)));
    assert!(!wake::display_held("PreventUserIdleDisplaySleep    many"));
    assert!(!wake::display_held(""));
}
