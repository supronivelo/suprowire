use super::*;

fn fixture() -> (Connection, Connection, String) {
    let local = Connection::open_in_memory().unwrap();
    local.execute_batch(include_str!("schema.sql")).unwrap();
    let bindings = Connection::open_in_memory().unwrap();
    for sql in [
        include_str!("../bindings.sql"),
        include_str!("../chat.sql"),
        include_str!("../pairing.sql"),
        include_str!("../pairing/work.sql"),
    ] {
        bindings.execute_batch(sql).unwrap();
    }
    let session = Uuid::new_v4().to_string();
    bindings.execute("INSERT INTO bindings(project,host,session,profile,origin,namespace,agent,generation,state,credential)
        VALUES('team','codex',?,'test','test','team','alice/team/bot','A','online','test')",[&session]).unwrap();
    (local, bindings, session)
}

#[test]
fn bounded_questions_and_choices() {
    for args in [
        json!({}),
        json!({"question":"   "}),
        json!({"question":"🦀".repeat(126)}),
        json!({"question":"Q","context":"x".repeat(1201)}),
        json!({"question":"Q","options":["a","a"]}),
        json!({"question":"Q","options":["a","b","c","d","e","f","g"]}),
        json!({"question":"Q","options":["💬".repeat(31)]}),
        json!({"question":"Q","options":["a\nb"]}),
        json!({"question":"Q","options":[],"allow_text":false}),
        json!({"question":"Q","host_only":"yes"}),
        json!({"question":"Q","session":"injected"}),
        json!({"question":"Q\u{202e}!"}),
    ] {
        assert!(Question::parse(args).is_err());
    }
    let q =
        Question::parse(json!({"question":"🦀".repeat(125),"options":["a","b","c","d","e","f"]}))
            .unwrap();
    assert!(q.allow_text && !q.host_only);
}

#[test]
fn duplicate_identifiers_expiry_and_private_payload() {
    let (mut local, bindings, session) = fixture();
    let q = Question::parse(
        json!({"question":"Private","context":"Sensitive","options":["Secret"],"host_only":true}),
    )
    .unwrap();
    let (id, created) = enqueue(&mut local, Host::Codex, &session, "A", &q).unwrap();
    assert!(created);
    assert_eq!(
        enqueue(&mut local, Host::Codex, &session, "A", &q).unwrap(),
        (id.clone(), false)
    );
    let job = collect_jobs(&local, &bindings).unwrap().pop().unwrap();
    assert_eq!(job.question, PRIVATE);
    assert!(job.context.is_none() && job.options.is_empty() && !job.allow_text);
    assert!(accept(&local, &bindings, &job, "Secret").is_err());
    local
        .execute("UPDATE questions SET created_at=?", [now() - TTL])
        .unwrap();
    assert!(!accept(&local, &bindings, &job, "Secret").unwrap());
    assert!(collect_jobs(&local, &bindings).unwrap().is_empty());
    assert_ne!(
        enqueue(&mut local, Host::Codex, &session, "A", &q)
            .unwrap()
            .0,
        id
    );
}

#[test]
fn first_answer_wins_and_paused_or_retired_routes_do_not_sync() {
    let (mut local, bindings, session) = fixture();
    let q =
        Question::parse(json!({"question":"Q","options":["Yes","No"],"allow_text":false})).unwrap();
    enqueue(&mut local, Host::Codex, &session, "A", &q).unwrap();
    bindings
        .execute(
            "INSERT INTO chat_state VALUES('A',unixepoch()+100,NULL)",
            [],
        )
        .unwrap();
    assert!(collect_jobs(&local, &bindings).unwrap().is_empty());
    bindings.execute("DELETE FROM chat_state", []).unwrap();
    let job = collect_jobs(&local, &bindings).unwrap().pop().unwrap();
    assert!(accept(&local, &bindings, &job, "yes").is_err());
    assert!(accept(&local, &bindings, &job, "No").unwrap());
    assert!(!accept(&local, &bindings, &job, "Yes").unwrap());
    let saved: String = local
        .query_row("SELECT answer FROM questions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(saved, "No");
    assert!(collect_jobs(&local, &bindings).unwrap()[0].resolved);
    bindings
        .execute("UPDATE bindings SET generation='B'", [])
        .unwrap();
    assert!(collect_jobs(&local, &bindings).unwrap().is_empty());
    assert!(!accept(&local, &bindings, &job, "Yes").unwrap());
}

#[test]
fn original_work_host_wins_over_main_binding_and_can_be_revoked() {
    let (mut local, bindings, _) = fixture();
    let session = Uuid::new_v4().to_string();
    let mid = Uuid::new_v4().to_string();
    bindings
        .execute(
            "INSERT INTO work_routes VALUES('A','claude',?,'key','return','thread')",
            [&session],
        )
        .unwrap();
    bindings
        .execute(
            "INSERT INTO notices(generation,mid,tid,seq) VALUES('A',?,'thread',1)",
            [&mid],
        )
        .unwrap();
    let q = Question::parse(json!({"question":"Q","message_id":mid})).unwrap();
    enqueue(&mut local, Host::Claude, &session, "A", &q).unwrap();
    let job = collect_jobs(&local, &bindings).unwrap().pop().unwrap();
    assert_eq!(job.host, Host::Claude);
    assert_eq!(job.binding.host, Host::Codex);
    assert!(accept(&local, &bindings, &job, &"x".repeat(1001)).is_err());
    bindings.execute("DELETE FROM work_routes", []).unwrap();
    assert!(!accept(&local, &bindings, &job, "Late").unwrap());
}

#[test]
fn standalone_work_questions_require_a_unique_session_mailbox() {
    let (_, bindings, _) = fixture();
    let session = Uuid::new_v4().to_string();
    assert!(standalone(&bindings, Host::Claude, &session).is_err());
    bindings
        .execute(
            "INSERT INTO work_routes VALUES('A','claude',?,'key','return','thread')",
            [&session],
        )
        .unwrap();
    assert_eq!(
        standalone(&bindings, Host::Claude, &session)
            .unwrap()
            .generation,
        "A"
    );
    bindings.execute("INSERT INTO bindings(project,host,session,profile,origin,namespace,agent,generation,state,credential)
        VALUES('team','claude',?,'test','test','team','alice/team/bot2','B','online','test')",[&session]).unwrap();
    assert!(
        matches!(standalone(&bindings,Host::Claude,&session),Err(e) if e.code=="ambiguous_sender")
    );
}
