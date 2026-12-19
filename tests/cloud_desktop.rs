//! Run the installed CLI against a loopback Cloud tenant for desktop pairings.
//! No personal SuproWire state, plugin or service is available to the tests.
use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use serde_json::{Value, json};
use std::{
    io::Write,
    process::Output,
    sync::{Arc, Mutex},
    time::Duration,
};
use tempfile::{TempDir, tempdir};
use tokio::{net::TcpListener, process::Command, time::timeout};

const ORG: &str = "0123456789abcdef0123456789abcdef";
const MEMBER: &str = "0e214917-06ce-4bfc-aa48-bbaa5cfa5b20";
const THREAD: &str = "ab30e682-12a6-454c-9fbe-39d29415a6cd";

struct Cloud {
    dir: TempDir,
    endpoint: String,
    proof: String,
    calls: Arc<Mutex<Vec<Value>>>,
    reply: Arc<Mutex<(StatusCode, Value)>>,
}

impl Cloud {
    async fn new() -> Self {
        let dir = tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/t/{ORG}", listener.local_addr().unwrap());
        let owner = suprowire::new_token().unwrap();
        let agent = suprowire::new_token().unwrap();
        for (file, key) in [("owner", &owner), ("agent", &agent)] {
            let mut profile = suprowire::files::open(&dir.path().join(file), true).unwrap();
            writeln!(profile, "{}", json!({"url":endpoint,"token":key})).unwrap();
        }
        let calls = Arc::new(Mutex::new(Vec::new()));
        let namespace = Arc::new(Mutex::new("work"));
        let reply = Arc::new(Mutex::new((StatusCode::OK, json!({"ok":true}))));
        let app = Router::new()
            .route(
                &format!("/t/{ORG}/v1/me"),
                post({
                    let owner = owner.clone();
                    let agent = agent.clone();
                    let namespace = namespace.clone();
                    async move |headers: HeaderMap| {
                        let role = if headers["authorization"] == format!("Bearer {owner}") {
                            "member"
                        } else if headers["authorization"] == format!("Bearer {agent}") {
                            "agent"
                        } else {
                            return (StatusCode::UNAUTHORIZED, Json(json!({"error":{"code":"unauthorized"}})));
                        };
                        let name = *namespace.lock().unwrap();
                        (StatusCode::OK, Json(json!({"owner":"alice","namespace":name,"role":role,"namespace_id":1})))
                    }
                }),
            )
            .route(
                &format!("/t/{ORG}/v1/suprowire_keys"),
                post({
                    let agent = agent.clone();
                    let calls = calls.clone();
                    async move |headers: HeaderMap, Json(body): Json<Value>| {
                        assert_eq!(headers["authorization"], format!("Bearer {agent}"));
                        // Cloud authorizes the person from the sending address.
                        assert!(!headers.contains_key("suprowire-owner"));
                        assert_eq!(body.as_object().unwrap().len(), 2);
                        assert!(body["public_key"].is_string());
                        calls.lock().unwrap().push(json!({"action":"suprowire_keys","to":body["to"]}));
                        (StatusCode::FORBIDDEN, Json(json!({"error":{"code":"sender_permission_required"}})))
                    }
                }),
            )
            .route(
                &format!("/t/{ORG}/v1/suprowire_delivery"),
                post({
                    let agent = agent.clone();
                    async move |headers: HeaderMap, Json(body): Json<Value>| {
                        assert_eq!(headers["authorization"], format!("Bearer {agent}"));
                        assert!(!headers.contains_key("suprowire-owner"));
                        if body.get("to").is_some() {
                            assert_eq!(body["to"], "alice/shop/code");
                        } else {
                            assert!(body["message_id"].is_string());
                        }
                        Json(json!({"message_id":THREAD,"recipient":"alice/shop/code"}))
                    }
                }),
            )
            .route(
                &format!("/t/{ORG}/v1/rpc"),
                axum::routing::get({
                    let agent = agent.clone();
                    async move |headers: HeaderMap, ws: axum::extract::ws::WebSocketUpgrade| {
                        use axum::extract::ws::Message;
                        assert_eq!(headers["authorization"], format!("Bearer {agent}"));
                        assert!(!headers.contains_key("suprowire-owner"));
                        ws.on_upgrade(async move |mut socket| {
                            while let Some(Ok(Message::Text(text))) = socket.recv().await {
                                let request: Value = serde_json::from_str(&text).unwrap();
                                assert_eq!(request["action"], "suprowire_delivery");
                                let body = &request["args"];
                                if body.get("to").is_some() {
                                    assert_eq!(body["to"], "alice/shop/code");
                                } else {
                                    assert!(body["message_id"].is_string());
                                }
                                let reply = json!({"data":{"message_id":THREAD,"recipient":"alice/shop/code"}});
                                if socket.send(Message::Text(reply.to_string().into())).await.is_err() {
                                    break;
                                }
                            }
                        })
                    }
                }),
            )
            .route(
                &format!("/t/{ORG}/v1/cloud_workspace"),
                post({
                    let calls = calls.clone();
                    let reply = reply.clone();
                    async move |headers: HeaderMap, Json(body): Json<Value>| {
                        // Contacts follow the chat's own address, never an
                        // owner profile that a second computer lacks.
                        let bearer = if body["action"] == "sender_contacts" { &agent } else { &owner };
                        calls.lock().unwrap().push(body);
                        assert_eq!(headers["authorization"], format!("Bearer {bearer}"));
                        let (status, data) = reply.lock().unwrap().clone();
                        (status, Json(data))
                    }
                }),
            );
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let cloud = Self {
            dir,
            endpoint,
            proof: suprowire::new_token().unwrap(),
            calls,
            reply,
        };
        cloud
            .run(&["internal", "setup", "--profile", "owner"])
            .await;
        cloud
    }

    async fn execute(&self, args: &[&str]) -> Output {
        let path = self.dir.path();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_suprowire"));
        cmd.current_dir(path)
            .env_clear()
            .env("HOME", path)
            .env("CODEX_THREAD_ID", THREAD)
            .env("SUPROWIRE_STATE_DIR", path.join("state"))
            .args(args)
            .kill_on_drop(true);
        timeout(Duration::from_secs(12), cmd.output())
            .await
            .unwrap()
            .unwrap()
    }

    async fn run(&self, args: &[&str]) -> Value {
        let out = self.execute(args).await;
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }

    async fn fail(&self, args: &[&str], expected: &str) {
        let out = self.execute(args).await;
        assert!(!out.status.success() && out.stdout.is_empty());
        let message = String::from_utf8(out.stderr).unwrap();
        assert!(message.contains(expected), "{args:?}: {message}");
        assert!(!message.contains(&self.proof));
    }

    fn respond(&self, body: Value) {
        *self.reply.lock().unwrap() = (StatusCode::OK, body);
    }

    fn check(&self, body: Value) {
        assert_eq!(*self.calls.lock().unwrap(), vec![body]);
        self.calls.lock().unwrap().clear();
    }
}

// One paired project chat in workspace work and no local account for shop.
async fn project_sources() -> (Cloud, rusqlite::Connection) {
    let c = Cloud::new().await;
    let root = c.dir.path().canonicalize().unwrap();
    let db = rusqlite::Connection::open(root.join("state/bindings.db")).unwrap();
    db.execute(
        "INSERT INTO bindings(project,host,session,profile,origin,namespace,agent,generation,state,credential,namespace_id,creation_type)
         SELECT ?1,'codex',?2,'unused',origin,namespace,
         'alice/'||namespace||'/code',namespace,'online','unused',namespace_id,'manual' FROM accounts",
        rusqlite::params![root.to_str(), uuid::Uuid::new_v4().to_string()],
    ).unwrap();
    let profile = root.join("agent");
    let agent: Value = serde_json::from_slice(&std::fs::read(&profile).unwrap()).unwrap();
    db.execute(
        "UPDATE bindings SET profile=?,credential=?,agent_id=8 WHERE generation='work'",
        rusqlite::params![profile.to_str(), suprowire::fingerprint(&agent["token"])],
    )
    .unwrap();
    (c, db)
}

#[tokio::test]
async fn direct_delivery_uses_the_main_profile_without_a_work_route() {
    let (c, db) = desktop_source().await;
    db.execute(
        "UPDATE bindings SET session=? WHERE generation=?",
        [THREAD, PAIRING],
    )
    .unwrap();
    for args in [
        &["delivery", "--to", "alice/shop/code"][..],
        &["delivery", THREAD],
        &["desktop", PAIRING, "delivery", THREAD],
    ] {
        let receipt = c.run(args).await;
        assert_eq!(receipt["recipient"], "alice/shop/code");
    }
    // A computer added with only an agent credential has no owner account.
    // It checks receipts and starts mail to its person's other workspaces.
    // Cloud, not this computer, decides whether that person may.
    db.execute("UPDATE accounts SET owner=NULL", []).unwrap();
    let receipt = c.run(&["delivery", "--to", "alice/shop/code"]).await;
    assert_eq!(receipt["message_id"], THREAD);
    c.fail(
        &["send", "alice/shop/code", "--body", "not a reply"],
        "SuproWire",
    )
    .await;
    c.check(json!({"action":"suprowire_keys","to":"alice/shop/code"}));
    c.fail(
        &["desktop", PAIRING, "delivery", MEMBER],
        "local profile no longer belongs",
    )
    .await;
}

const PAIRING: &str = "9806f083-ac12-426f-a415-aedcb4ab8670";

async fn desktop_source() -> (Cloud, rusqlite::Connection) {
    let (c, db) = project_sources().await;
    db.execute(
        "UPDATE bindings SET generation=?,creation_type='manual' WHERE generation='work'",
        [PAIRING],
    )
    .unwrap();
    (c, db)
}

#[tokio::test]
async fn desktop_contacts_only_list_authorized_remote_targets_of_the_pinned_owner() {
    let (c, db) = desktop_source().await;
    let args = ["desktop", PAIRING, "contacts"];
    let command = json!({"action":"sender_contacts"});
    *c.reply.lock().unwrap() = (
        StatusCode::FORBIDDEN,
        json!({"error":{"code":"sender_permission_required"}}),
    );
    assert_eq!(c.run(&args).await["contacts"], json!([]));
    c.check(command.clone());
    let contact = json!({"agent":"alice/shop/code","state":"offline"});
    let valid = json!({"namespace":"work","owner":"alice","contacts":[contact],"truncated":false});
    c.respond(valid.clone());
    assert_eq!(
        c.run(&args).await,
        json!({
            "agent":"alice/work/code","namespace":"work","namespace_id":1,"agent_id":8,
            "contacts":[contact],"truncated":false
        })
    );
    c.check(command.clone());
    // The client and computer pass through clean, and nothing else does.
    let named = json!({"agent":"alice/shop/code","state":"online","client":"codex",
        "computer":" Studio\nMac ","receiver":"secret"});
    c.respond(json!({"namespace":"work","owner":"alice","contacts":[named],"truncated":false}));
    assert_eq!(
        c.run(&args).await["contacts"],
        json!([{"agent":"alice/shop/code","state":"online","client":"codex","computer":"Studio Mac"}])
    );
    c.check(command.clone());
    for (field, value) in [
        ("owner", json!("bob")),
        ("namespace", json!("other")),
        ("truncated", json!(0)),
        (
            "contacts",
            json!([{"agent":"bob/shop/code","state":"online"}]),
        ),
        (
            "contacts",
            json!([{"agent":"alice/work/other","state":"online"}]),
        ),
        ("contacts", json!(vec![contact.clone(); 513])),
    ] {
        let mut bad = valid.clone();
        bad[field] = value;
        c.respond(bad);
        assert!(!c.execute(&args).await.status.success());
        c.check(command.clone());
    }
    let mut newer = valid.clone();
    newer["contacts"][0]["state"] = json!("active");
    c.respond(newer);
    assert_eq!(c.run(&args).await["contacts"][0]["state"], "unknown");
    c.check(command.clone());
    c.respond(valid);
    db.execute("INSERT INTO bindings(project,host,profile,origin,namespace,agent,generation,state,credential)
         SELECT project,host,profile,origin,'shop','alice/shop/old','removed','off','old'
         FROM bindings WHERE generation=?", [PAIRING]).unwrap();
    // A disconnected destination helper cannot hide a valid direct contact.
    assert_eq!(c.run(&args).await["contacts"], json!([contact]));
    c.check(command.clone());
    db.execute(
        "UPDATE bindings SET host='claude' WHERE generation='removed'",
        [],
    )
    .unwrap();
    assert_eq!(c.run(&args).await["contacts"], json!([contact]));
    c.check(command.clone());
    db.execute("DELETE FROM bindings WHERE generation='removed'", [])
        .unwrap();
    db.execute("INSERT INTO accounts(namespace,origin,username,preferred) VALUES('shop','https://other.invalid','alice',0)",[]).unwrap();
    assert_eq!(c.run(&args).await["contacts"], json!([]));
    c.check(command.clone());
    db.execute(
        "UPDATE accounts SET origin=?, username='bob' WHERE namespace='shop'",
        [&c.endpoint],
    )
    .unwrap();
    assert_eq!(c.run(&args).await["contacts"], json!([]));
    c.check(command.clone());
    // A computer added with only this address lists the same contacts.
    db.execute(
        "UPDATE accounts SET origin=?, username='alice', owner=NULL",
        [&c.endpoint],
    )
    .unwrap();
    assert_eq!(c.run(&args).await["contacts"], json!([contact]));
    c.check(command);
}

#[tokio::test]
async fn desktop_rejects_replaced_pairings_and_stale_or_unauthorized_drafts() {
    let (c, db) = desktop_source().await;
    let args = ["desktop", PAIRING, "contacts"];
    let send = [
        "desktop",
        PAIRING,
        "send",
        "alice/shop/code",
        "--from",
        "alice/work/code",
        "--body",
        "test",
        "--idempotency-key",
        THREAD,
    ];
    for (status, code, exit) in [
        (403, "sender_permission_required", 23),
        (409, "quota_exceeded", 21),
        (409, "read_only", 22),
        (401, "sender_inactive", 20),
        (400, "invalid_arguments", 25),
        (502, "bad_response", 26),
    ] {
        *c.reply.lock().unwrap() = (
            StatusCode::from_u16(status).unwrap(),
            json!({"error":{"code":code}}),
        );
        let out = c.execute(&send).await;
        assert_eq!(out.status.code(), Some(exit));
        assert!(out.stdout.is_empty());
        c.check(json!({"action":"sender_contacts"}));
    }
    c.respond(json!({"namespace":"work","owner":"alice","contacts":[],"truncated":false}));
    assert_eq!(c.execute(&send).await.status.code(), Some(24));
    c.check(json!({"action":"sender_contacts"}));
    let mut stale = send;
    stale[5] = "alice/work/renamed";
    c.fail(&stale, "source").await;
    c.fail(
        &["desktop", PAIRING, "contacts", "--profile", "owner"],
        "profile",
    )
    .await;
    c.fail(&["desktop", PAIRING, "delivery", MEMBER], "profile")
        .await;
    db.execute(
        "UPDATE bindings SET state='off' WHERE generation=?",
        [PAIRING],
    )
    .unwrap();
    c.fail(&args, "profile").await;
    db.execute(
        "UPDATE bindings SET state='online',session=NULL WHERE generation=?",
        [PAIRING],
    )
    .unwrap();
    c.fail(&args, "does not belong").await;
    assert!(c.calls.lock().unwrap().is_empty());
    assert_eq!(
        db.query_row("SELECT count(*) FROM work_routes", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}
