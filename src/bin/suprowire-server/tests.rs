//! Exercise the real SQLite transactions, including failure and retry paths.
use super::{
    accounts::{self, Mode},
    storage::{self, Store},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::io::Cursor;
use suprowire::{Error, Result, new_token, sha256};
use tempfile::{TempDir, tempdir};
use uuid::Uuid;

struct Team {
    root: TempDir,
    store: Store,
    owner: String,
    code: String,
    review: String,
}

pub(super) fn http_fixture() -> (TempDir, Store, String, String) {
    let team = Team::new();
    (team.root, team.store, team.code, team.review)
}

impl Team {
    fn new() -> Self {
        let root = tempdir().unwrap();
        let path = root.path().join("live.sqlite");
        let db = storage::initialize(&path, true).unwrap();
        let invite = accounts::invite(&db, "team", "alice", Mode::Bootstrap).unwrap();
        let store = Store::new(path, db);
        let mut t = Team {
            root,
            store,
            owner: new_token().unwrap(),
            code: new_token().unwrap(),
            review: new_token().unwrap(),
        };
        t.ok(
            invite["invitation"].as_str().unwrap(),
            "enroll",
            json!({"namespace":"team","owner":"alice","token":t.owner}),
        );
        t.code = t.register(&t.owner, "code", "namespace");
        t.review = t.register(&t.owner, "review", "private");
        t
    }
    fn db(&self) -> Connection {
        Connection::open(self.root.path().join("live.sqlite")).unwrap()
    }
    fn call(&self, key: &str, action: &str, args: Value) -> Result<Value> {
        self.store.call(&sha256(key), action, args).map(|r| r.data)
    }
    fn ok(&self, key: &str, action: &str, args: Value) -> Value {
        self.call(key, action, args).unwrap()
    }
    fn denied(&self, key: &str, action: &str, args: Value, status: u16) -> Error {
        let e = self.call(key, action, args).unwrap_err();
        assert_eq!(e.status, status, "{action}: {e:?}");
        e
    }
    fn register(&self, owner: &str, name: &str, visibility: &str) -> String {
        let token = new_token().unwrap();
        let args =
            json!({"name":name,"token":token,"visibility":visibility,"creation_type":"manual"});
        let first = self.ok(owner, "register", args.clone());
        assert_eq!(self.ok(owner, "register", args), first);
        token
    }
    fn member(&self) -> String {
        let invitation = self.ok(&self.owner, "invite", json!({"owner":"bob"}));
        let key = new_token().unwrap();
        let args = json!({"namespace":"team","owner":"bob","token":key});
        let proof = invitation["invitation"].as_str().unwrap();
        assert_eq!(self.ok(proof, "enroll", args.clone())["role"], "member");
        self.denied(proof, "enroll", args, 403);
        key
    }
    fn send_args(&self) -> Value {
        json!({"to":"alice/team/review","subject":"Příloha 📫","body":"Hello\nworld","idempotency_key":Uuid::new_v4().to_string()})
    }
    fn upload_args(&self) -> Value {
        let mut buf = Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(2, 2)
            .write_to(&mut buf, image::ImageFormat::Png)
            .unwrap();
        json!({"filename":"test.png","mime_type":"image/png","data_base64":STANDARD.encode(buf.into_inner()),"idempotency_key":new_token().unwrap()})
    }
}

#[test]
fn short_recipients_use_only_visible_contacts_and_retries_keep_the_original_target() {
    let t = Team::new();
    let bob = t.member();
    t.register(&bob, "review", "private");
    let send = |to: &str| json!({"to":to,"body":"\n  Zkontroluj prosím API 🧪  \nDetail","idempotency_key":new_token().unwrap()});
    let request = send("review");
    let sent = t.ok(&t.code, "send", request.clone());
    assert_eq!(sent["message"]["recipient"], "alice/team/review");
    assert_eq!(sent["message"]["subject"], "Zkontroluj prosím API 🧪");
    t.denied(&t.code, "send", send("bob:review"), 404);
    t.ok(
        &bob,
        "visibility",
        json!({"name":"review","visibility":"namespace"}),
    );
    let err = t.denied(&t.code, "send", send("review"), 409);
    assert_eq!(err.code, "ambiguous_recipient");
    t.denied(&t.code, "delivery", json!({"to":"review"}), 409);
    t.denied(&t.code, "delivery", json!({"to":"bob/else/review"}), 404);
    t.denied(&t.code, "send", send("bob/review"), 404);
    t.denied(&t.code, "send", send("bob/else/review"), 404);
    t.denied(&t.review, "send", send("bob:review"), 404);
    let replay = t.ok(&t.code, "send", request);
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["message"], sent["message"]);
    assert_eq!(
        t.db()
            .query_row("SELECT count(*) FROM messages", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
    for to in ["bob:review", "bob/team/review"] {
        let mut letter = send(to);
        letter["body"] = json!("ř".repeat(90));
        let result = t.ok(&t.code, "send", letter);
        assert_eq!(result["message"]["recipient"], "bob/team/review");
        assert_eq!(result["message"]["subject"], format!("{}…", "ř".repeat(79)));
    }
}

#[test]
fn membership_links_are_scoped_single_use_expiring_and_replaceable() {
    let t = Team::new();
    let db = t.db();
    assert!(accounts::invite(&db, "team", "another", Mode::Bootstrap).is_err());
    let bob = t.member();
    t.denied(&bob, "invite", json!({"owner":"eve"}), 403);
    t.denied(&t.owner, "invite", json!({"owner":"bob"}), 409);
    let invite = || {
        t.ok(&t.owner, "invite", json!({"owner":"eve"}))["invitation"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let claim = json!({"namespace":"team","owner":"eve","token":new_token().unwrap()});
    // A pre-upgrade file proof was never issued as a link.
    let old = new_token().unwrap();
    db.execute("INSERT INTO owners(namespace,owner,role,invitation_hash,expires) VALUES('team','eve','member',?,unixepoch()+86400)", [sha256(&old)]).unwrap();
    t.denied(&old, "enroll", claim.clone(), 403);
    let superseded = invite();
    let expired = invite();
    t.denied(&superseded, "enroll", claim.clone(), 403);
    let remaining: i64 = db
        .query_row(
            "SELECT expires-unixepoch() FROM owners WHERE owner='eve'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!((590..=600).contains(&remaining));
    db.execute("UPDATE owners SET expires=0", []).unwrap();
    t.denied(&expired, "enroll", claim.clone(), 403);
    let fresh = invite();
    for (field, value) in [("namespace", "other"), ("owner", "alice")] {
        let mut tampered = claim.clone();
        tampered[field] = json!(value);
        t.denied(&fresh, "enroll", tampered, 403);
    }
    t.denied(
        &fresh,
        "enroll",
        json!({"namespace":"team","owner":"eve","token":fresh}),
        409,
    );
    assert_eq!(t.ok(&fresh, "enroll", claim.clone())["role"], "member");
    t.denied(&fresh, "enroll", claim, 403);
    t.denied(
        &fresh,
        "enroll",
        json!({"namespace":"team","owner":"eve","token":new_token().unwrap()}),
        403,
    );
    t.denied(&t.owner, "invite", json!({"owner":"eve"}), 409);
    accounts::invite(&db, "team", "bob", Mode::Recover).unwrap();
    db.execute("UPDATE owners SET expires=0", []).unwrap();
    t.denied(&t.owner, "invite", json!({"owner":"bob"}), 409);
    t.denied(&bob, "me", json!({}), 401);
}

#[test]
fn address_creation_type_is_required_and_follows_the_original_mailbox() {
    let t = Team::new();
    let token = new_token().unwrap();
    let mut args = json!({"name":"qa","token":token});
    t.denied(&t.owner, "register", args.clone(), 400);
    for bad in [
        json!(null),
        json!("unknown"),
        json!("Manual"),
        json!(1),
        json!({"manual":null}),
    ] {
        args["creation_type"] = bad;
        t.denied(&t.owner, "register", args.clone(), 400);
    }
    args["creation_type"] = json!("automatic");
    let registered = t.ok(&t.owner, "register", args.clone());
    assert_eq!(registered["creation_type"], "automatic");
    assert_eq!(t.ok(&t.owner, "register", args.clone()), registered);
    args["creation_type"] = json!("manual");
    t.denied(&t.owner, "register", args, 409);

    let identity = t.ok(&token, "identity", json!({}));
    assert_eq!(identity["creation_type"], "automatic");
    assert_eq!(
        identity["contacts"],
        json!([{"agent":"alice/team/code"},{"agent":"alice/team/review"}])
    );
    let address = t.ok(
        &t.owner,
        "rename_agent",
        json!({"agent":"alice/team/qa","agent_id":identity["agent_id"],"new_name":"renamed"}),
    );
    let rotated = new_token().unwrap();
    t.ok(
        &t.owner,
        "rotate",
        json!({"name":"renamed","token":rotated}),
    );
    assert_eq!(
        t.ok(&rotated, "me", json!({}))["creation_type"],
        "automatic"
    );
    let list = t.ok(&t.owner, "agents", json!({}));
    let found = list["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["agent"] == address["agent"])
        .unwrap();
    assert_eq!(found["creation_type"], "automatic");
    assert_eq!(found["agent_id"], identity["agent_id"]);
    let reused = t.ok(
        &t.owner,
        "register",
        json!({"name":"qa","token":new_token().unwrap(),"creation_type":"generated"}),
    );
    assert_eq!(reused["creation_type"], "generated");
}

#[test]
fn revocation_and_rotation_do_not_resurrect_retired_keys() {
    let t = Team::new();
    t.denied(&t.code, "agents", json!({}), 401);
    t.denied(&t.owner, "inbox", json!({}), 401);
    t.denied(
        &t.owner,
        "register",
        json!({"name":"review","token":new_token().unwrap(),"creation_type":"manual"}),
        409,
    );
    let key = new_token().unwrap();
    let args = json!({"name":"code","token":key});
    let result = t.ok(&t.owner, "rotate", args.clone());
    assert_eq!(t.ok(&t.owner, "rotate", args.clone()), result);
    assert_eq!(t.ok(&key, "me", json!({}))["agent"], "alice/team/code");
    t.denied(&t.code, "me", json!({}), 401);
    t.ok(&t.owner, "revoke", json!({"name":"code"}));
    t.denied(&key, "me", json!({}), 401);
    t.denied(&t.owner, "rotate", args, 409);
    for used in [&t.code, &key, &t.owner, &t.review] {
        assert_eq!(
            t.denied(
                &t.owner,
                "register",
                json!({"name":"other","token":used,"creation_type":"manual"}),
                409
            )
            .code,
            "key_reused"
        );
    }
    let fresh = new_token().unwrap();
    t.ok(&t.owner, "rotate", json!({"name":"code","token":fresh}));
    assert_eq!(t.ok(&fresh, "me", json!({}))["agent"], "alice/team/code");
}

#[test]
fn disable_recover_and_preserve_history() {
    let t = Team::new();
    let msg = t.ok(&t.code, "send", t.send_args());
    let db = t.db();
    accounts::disable(&db, "team", "alice").unwrap();
    for k in [&t.owner, &t.code, &t.review] {
        t.denied(k, "me", json!({}), 401);
    }
    let invite = accounts::invite(&db, "team", "alice", Mode::Recover).unwrap();
    let owner = new_token().unwrap();
    let user = t.ok(
        invite["invitation"].as_str().unwrap(),
        "restore",
        json!({"namespace":"team","owner":"alice","token":owner}),
    );
    assert_eq!(user["role"], "admin");
    let agents = t.ok(&owner, "agents", json!({}));
    assert!(
        agents["agents"]
            .as_array()
            .unwrap()
            .iter()
            .all(|a| a["active"] == false)
    );
    let key = new_token().unwrap();
    t.ok(&owner, "rotate", json!({"name":"review","token":key}));
    assert_eq!(
        t.ok(&key, "inbox", json!({}))["messages"][0],
        msg["message"]
    );
}

#[test]
fn four_agents_and_namespace_cursors_are_isolated() {
    let t = Team::new();
    let bob = t.member();
    let qa = t.register(&bob, "qa", "namespace");
    let other = t.register(&bob, "other", "namespace");
    t.ok(
        &t.owner,
        "visibility",
        json!({"name":"review","visibility":"namespace"}),
    );
    let agents = [
        ("alice/team/code", &t.code),
        ("alice/team/review", &t.review),
        ("bob/team/qa", &qa),
        ("bob/team/other", &other),
    ];
    for (from, k) in agents {
        for (to, _) in agents {
            let mut args = t.send_args();
            args["to"] = json!(to);
            if from == to {
                t.denied(k, "send", args, 404);
                continue;
            }
            let msg = t.ok(k, "send", args);
            assert_eq!(msg["message"]["sender"], from);
            assert_eq!(msg["message"]["recipient"], to);
        }
        assert_eq!(
            t.ok(k, "identity", json!({}))["contacts"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
    }
    for (_, k) in agents {
        assert_eq!(
            t.ok(k, "inbox", json!({}))["messages"]
                .as_array()
                .unwrap()
                .len(),
            3
        )
    }
    let i = accounts::invite(&t.db(), "another", "alice", Mode::Bootstrap).unwrap();
    let owner = new_token().unwrap();
    t.ok(
        i["invitation"].as_str().unwrap(),
        "enroll",
        json!({"namespace":"another","owner":"alice","token":owner}),
    );
    let code = t.register(&owner, "code", "namespace");
    let review = t.register(&owner, "review", "namespace");
    assert_eq!(t.ok(&review, "inbox", json!({}))["messages"], json!([]));
    assert_eq!(
        t.denied(&code, "send", t.send_args(), 404).code,
        "invalid_recipient"
    );
    // On a standalone server an identical owner handle in two namespaces
    // neither shares keys nor authorizes looking up a receipt or a reply.
    for action in ["keys", "delivery"] {
        let err = t.denied(&code, action, json!({"to":"alice/team/review"}), 404);
        assert_eq!(err.code, "invalid_recipient");
    }
    let mut local = t.send_args();
    local["to"] = json!("alice/another/review");
    let sent = t.ok(&code, "send", local);
    assert_eq!(sent["message"]["sequence"], 1);
    let tid = &sent["message"]["thread_id"];
    t.denied(&t.review, "keys", json!({"thread_id":tid}), 404);
    t.denied(
        &t.review,
        "reply",
        json!({"thread_id":tid,"body":"No","idempotency_key":new_token().unwrap()}),
        404,
    );
    assert_eq!(
        t.ok(&t.code, "send", t.send_args())["message"]["sequence"],
        13
    );
}

#[test]
fn visibility_requires_mutual_consent_even_for_replies() {
    let t = Team::new();
    let bob = t.member();
    let qa = t.register(&bob, "qa", "namespace");
    let mut args = t.send_args();
    args["to"] = json!("bob/team/qa");
    t.denied(&t.review, "send", args.clone(), 404);
    let msg = t.ok(&t.code, "send", args.clone())["message"].clone();
    t.ok(
        &t.owner,
        "visibility",
        json!({"name":"code","visibility":"private"}),
    );
    let tid = &msg["thread_id"];
    for key in [&t.code, &qa] {
        t.denied(
            key,
            "reply",
            json!({"thread_id":tid,"body":"More","idempotency_key":"reply-key"}),
            404,
        );
        assert_eq!(
            t.ok(key, "thread", json!({"thread_id":tid}))["messages"][0],
            msg
        );
    }
    assert_eq!(
        t.ok(&t.code, "send", args),
        json!({"message":msg,"replayed":true})
    );
    assert_eq!(
        t.ok(&t.code, "identity", json!({}))["contacts"],
        json!([{"agent":"alice/team/review"}])
    );
    t.denied(&t.review, "thread", json!({"thread_id":tid}), 404);
}

#[test]
fn idempotency_receipts_pagination_and_acknowledgement() {
    let t = Team::new();
    let mut args = t.send_args();
    let first = t.ok(&t.code, "send", args.clone())["message"].clone();
    args["attachment_ids"] = json!([]);
    assert_eq!(
        t.ok(&t.code, "send", args.clone()),
        json!({"message":first,"replayed":true})
    );
    for field in ["body", "subject", "to"] {
        let mut changed = args.clone();
        changed[field] = json!("bob/team/other");
        t.denied(&t.code, "send", changed, 409);
    }
    let tid = &first["thread_id"];
    let mut reply = json!({"thread_id":tid,"body":"Hi","idempotency_key":args["idempotency_key"]});
    let second = t.ok(&t.review, "reply", reply.clone())["message"].clone();
    assert_eq!(t.ok(&t.review, "reply", reply.clone())["replayed"], true);
    t.denied(&t.code, "reply", reply.clone(), 409);
    reply["idempotency_key"] = json!("next-key");
    let third = t.ok(&t.code, "reply", reply)["message"].clone();
    let page = t.ok(&t.review, "inbox", json!({"limit":1}));
    assert_eq!(
        page,
        json!({"messages":[first],"next_cursor":"1","last_cursor":"1"})
    );
    assert_eq!(
        t.ok(&t.review, "inbox", json!({"after":"1"}))["messages"],
        json!([third])
    );
    assert_eq!(
        t.ok(&t.review, "inbox", json!({"after":"3"})),
        json!({"messages":[],"last_cursor":"3","next_cursor":null})
    );
    let thread = t.ok(&t.code, "thread", json!({"thread_id":tid,"limit":2}));
    assert_eq!(thread["messages"], json!([first, second]));
    assert_eq!(
        thread["thread"]["participants"],
        json!(["alice/team/code", "alice/team/review"])
    );
    assert_eq!(thread["next_cursor"], "2");
    let ack = json!({"message_id":first["id"]});
    t.denied(&t.code, "acknowledge", ack.clone(), 404);
    let receipt = t.ok(&t.review, "acknowledge", ack.clone());
    assert_eq!(receipt, t.ok(&t.review, "acknowledge", ack));
    assert_eq!(
        receipt["read_at"],
        t.ok(&t.code, "thread", json!({"thread_id":tid}))["messages"][0]["read_at"]
    );
}

#[test]
fn delivery_is_a_recipient_report_and_never_implies_read_or_reply() {
    let t = Team::new();
    let first = t.ok(&t.code, "send", t.send_args())["message"].clone();
    let query = json!({"message_id":first["id"]});
    let status = || t.ok(&t.code, "delivery", query.clone());
    let before = status();
    assert_eq!(before["created_at"], first["created_at"]);
    assert_eq!(before, t.ok(&t.code, "delivery", json!({"to":"review"})));
    for field in ["delivered_at", "read_at", "reply_in_thread_at"] {
        assert_eq!(before.get(field), Some(&Value::Null));
    }
    assert!(first["previous_message_id"].is_null());
    t.denied(&t.code, "delivered", query.clone(), 404);
    t.denied(&t.review, "delivery", query.clone(), 404);
    t.denied(
        &t.review,
        "delivered",
        json!({"message_id":first["id"],"delivered_at":"fake"}),
        400,
    );
    t.denied(
        &t.code,
        "delivery",
        json!({"message_id":first["id"],"to":"review"}),
        400,
    );
    t.denied(&t.code, "delivery", json!({}), 400);
    let at = t.ok(&t.review, "delivered", query.clone());
    assert!(at["delivered_at"].is_string());
    assert_eq!(at, t.ok(&t.review, "delivered", query.clone()));
    assert_eq!(status()["delivered_at"], at["delivered_at"]);
    assert!(status()["read_at"].is_null());
    let tid = &first["thread_id"];
    let next = t.ok(
        &t.code,
        "reply",
        json!({"thread_id":tid,"body":"Details","idempotency_key":"additional"}),
    );
    assert_eq!(next["message"]["previous_message_id"], first["id"]);
    assert!(status()["reply_in_thread_at"].is_null());
    let ack = t.ok(&t.review, "acknowledge", query.clone());
    assert_eq!(status()["read_at"], ack["read_at"]);
    let reply = t.ok(
        &t.review,
        "reply",
        json!({"thread_id":tid,"body":"OK","idempotency_key":"reviewed"}),
    );
    assert_eq!(
        reply["message"]["previous_message_id"],
        next["message"]["id"]
    );
    assert_eq!(
        status()["reply_in_thread_at"],
        reply["message"]["created_at"]
    );
    assert_eq!(
        t.ok(&t.code, "delivery", json!({"to":"alice:review"}))["message_id"],
        next["message"]["id"]
    );
}

#[test]
fn reject_invalid_schemas_and_spoofing() {
    let t = Team::new();
    for arg in [
        json!({"after":2}),
        json!({"after":"-2"}),
        json!({"after":"1.0"}),
        json!({"after":"9223372036854775808"}),
        json!({"limit":0}),
        json!({"limit":51}),
        json!({"limit":false}),
        json!({"limit":null}),
        json!({"thread_id":"wrong"}),
    ] {
        t.denied(&t.code, "inbox", arg, 400);
    }
    for (op, args) in [
        ("thread", json!({})),
        ("thread", json!({"thread_id":"id"})),
        ("identity", json!({"namespace":"fake"})),
        ("get_image", json!({"attachment_id":null})),
        ("acknowledge", json!({"message_id":[]})),
    ] {
        t.denied(&t.code, op, args, 400);
    }
    for (field, v) in [
        ("body", json!(" ")),
        ("body", json!("x".repeat(16001))),
        ("body", json!("a\0b")),
        ("body", json!({})),
        ("sender_id", json!(3)),
        ("subject", json!("\rtest")),
        ("subject", json!("x".repeat(161))),
        ("to", json!("two/bob/team/code")),
        ("to", Value::Null),
        ("attachment_ids", json!([[]])),
        ("idempotency_key", json!("x")),
    ] {
        let mut args = t.send_args();
        args[field] = v;
        t.denied(&t.code, "send", args, 400);
    }
}

#[test]
fn subjects_skip_empty_control_lines_and_remain_single_line() {
    let t = Team::new();
    for c in [
        '\u{1}', '\u{85}', '\u{2028}', '\u{2029}', '\u{202e}', '\u{2066}',
    ] {
        let mut args = t.send_args();
        args["subject"] = json!(format!("before{c}after"));
        t.denied(&t.code, "send", args.clone(), 400);
        args.as_object_mut().unwrap().remove("subject");
        args["body"] = json!(format!("{c}\nbefore{c}after"));
        let msg = t.ok(&t.code, "send", args);
        assert_eq!(msg["message"]["subject"], "before after");
    }
}

#[test]
fn attachment_access_integrity_and_atomic_linking() {
    let t = Team::new();
    let mut upload = t.upload_args();
    let image = t.ok(&t.code, "upload_image", upload.clone())["attachment"].clone();
    assert_eq!(
        t.ok(&t.code, "upload_image", upload.clone())["replayed"],
        true
    );
    upload["filename"] = json!("changed.png");
    t.denied(&t.code, "upload_image", upload.clone(), 409);
    upload["idempotency_key"] = json!(new_token().unwrap());
    let other = t.ok(&t.code, "upload_image", upload.clone())["attachment"].clone();
    let get = json!({"attachment_id":image["id"]});
    t.denied(&t.review, "get_image", get.clone(), 404);
    let mut args = t.send_args();
    args["attachment_ids"] = json!([image["id"], image["id"]]);
    t.denied(&t.code, "send", args.clone(), 400);
    args["attachment_ids"] = json!([other["id"], image["id"]]);
    let db = t.db();
    db.execute_batch("CREATE TRIGGER fail_link BEFORE INSERT ON message_images BEGIN SELECT RAISE(FAIL,'interrupted'); END;").unwrap();
    assert!(t.call(&t.code, "send", args.clone()).is_err());
    assert_eq!(
        db.query_row("SELECT count(*) FROM threads", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    t.denied(&t.review, "get_image", get.clone(), 404);
    db.execute_batch("DROP TRIGGER fail_link;").unwrap();
    let msg = t.ok(&t.code, "send", args.clone());
    assert_eq!(msg["message"]["attachments"], json!([other, image]));
    assert_eq!(msg["message"]["sequence"], 1);
    args["attachment_ids"] = json!([image["id"], other["id"]]);
    t.denied(&t.code, "send", args.clone(), 409);
    args["to"] = json!("alice/team/code");
    t.denied(&t.review, "send", args, 404);
    for k in [&t.code, &t.review] {
        assert_eq!(
            t.ok(k, "get_image", get.clone())["data_base64"],
            upload["data_base64"]
        )
    }
    let qa = t.register(&t.owner, "qa", "private");
    t.denied(&qa, "get_image", get.clone(), 404);
    db.execute("UPDATE images SET data=zeroblob(size_bytes)", [])
        .unwrap();
    assert_eq!(
        t.denied(&t.review, "get_image", get, 500).code,
        "corrupt_image"
    );
}

#[test]
fn image_quotas_and_invalid_filenames() {
    let t = Team::new();
    let mut args = t.upload_args();
    for file in [
        "../secret.png",
        "a\\b",
        "x:y",
        " x.png",
        "bad\u{202e}.png",
        "..",
        "a\0b",
    ] {
        args["filename"] = json!(file);
        t.denied(&t.code, "upload_image", args.clone(), 400);
    }
    args["filename"] = json!("ok.png");
    for _ in 0..32 {
        args["idempotency_key"] = json!(new_token().unwrap());
        t.ok(&t.code, "upload_image", args.clone());
    }
    let last = t.ok(&t.code, "upload_image", args.clone());
    assert_eq!(last["replayed"], true);
    args["idempotency_key"] = json!(new_token().unwrap());
    t.denied(&t.code, "upload_image", args.clone(), 409);
    t.ok(&t.review, "upload_image", args.clone());
    let mut send = t.send_args();
    send["attachment_ids"] = json!([last["attachment"]["id"]]);
    t.ok(&t.code, "send", send);
    t.ok(&t.code, "upload_image", args);
}

#[test]
fn snapshot_includes_live_wal_and_never_clobbers() {
    let t = Team::new();
    let copy = t.root.path().join("snapshot");
    let db = t.db();
    storage::backup(&db, &copy).unwrap();
    t.member();
    assert!(storage::backup(&db, &copy).is_err());
    let snapshot = storage::initialize(&copy, false).unwrap();
    assert_eq!(
        snapshot
            .query_row("SELECT count(*) FROM owners", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        snapshot
            .query_row("PRAGMA application_id", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0x41524c59
    );
    assert_eq!(
        snapshot
            .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        12
    );
    let bytes = std::fs::read(copy).unwrap();
    for key in [&t.owner, &t.code, &t.review] {
        assert!(!bytes.windows(key.len()).any(|s| s == key.as_bytes()))
    }
}

#[test]
fn version_ten_backfills_only_generated_names_and_never_reclassifies() {
    let t = Team::new();
    let examples = [
        ("codex-a0b1c2d3e4", "generated"),
        ("claude-0000000000", "generated"),
        ("codex-123456789", "manual"),
        ("claude-abcdef12345", "manual"),
        ("codex-abcdef123z", "manual"),
        ("custom-0123456789", "manual"),
    ];
    for (name, _) in examples {
        t.register(&t.owner, name, "private");
    }
    let path = t.root.path().join("v10.sqlite");
    storage::backup(&t.db(), &path).unwrap();
    Connection::open(&path)
        .unwrap()
        .execute_batch("ALTER TABLE agents DROP COLUMN creation_type; PRAGMA user_version=10;")
        .unwrap();
    let db = storage::initialize(&path, false).unwrap();
    for (name, expected) in examples {
        let actual: String = db
            .query_row(
                "SELECT creation_type FROM agents WHERE name=?",
                [name],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(actual, expected, "{name}");
    }
    assert!(
        db.execute("UPDATE agents SET creation_type='bad'", [])
            .is_err()
    );
    db.execute(
        "UPDATE agents SET name='app' WHERE name='codex-a0b1c2d3e4'",
        [],
    )
    .unwrap();
    drop(db);
    let db = storage::initialize(&path, false).unwrap();
    assert_eq!(
        db.query_row(
            "SELECT creation_type FROM agents WHERE name='app'",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "generated"
    );
}

#[test]
fn upgrades_preserve_the_mailbox_and_add_missing_tables() {
    let team = Team::new();
    let sent = team.ok(&team.code, "send", team.send_args());
    for version in [5, 8, 9, 11] {
        let path = team.root.path().join(format!("v{version}.sqlite"));
        storage::backup(&team.db(), &path).unwrap();
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "DROP TRIGGER remove_retired_drafts; DROP TRIGGER retire_project_return; DROP TABLE project_returns;
            DROP TABLE sealed_messages; DROP TABLE agent_public_keys;",
        )
        .unwrap();
        if version < 9 {
            db.execute_batch("DROP TABLE thread_returns").unwrap();
        }
        if version == 5 {
            db.execute_batch(
                "DROP TABLE receiver_clients; DROP TABLE chat_access;
                DROP TABLE delivery_receipts; DROP INDEX sent_order;",
            )
            .unwrap();
        }
        db.pragma_update(None, "user_version", version).unwrap();
        drop(db);
        let db = storage::initialize(&path, false).unwrap();
        assert_eq!(
            db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            12
        );
        for table in [
            "agent_public_keys",
            "sealed_messages",
            "thread_returns",
            "project_returns",
            "receiver_clients",
            "chat_access",
            "delivery_receipts",
        ] {
            assert!(db.prepare(&format!("SELECT * FROM {table}")).is_ok());
        }
        let upgraded = Store::new(path, db);
        let inbox = upgraded
            .call(&sha256(&team.review), "inbox", json!({}))
            .unwrap()
            .data;
        assert_eq!(inbox["messages"][0]["id"], sent["message"]["id"]);
    }
}

#[test]
fn upgrades_version_six_without_manufacturing_delivery_receipts() {
    let team = Team::new();
    let msg = team.ok(&team.code, "send", team.send_args())["message"].clone();
    let id = json!({"message_id":msg["id"]});
    let ack = team.ok(&team.review, "acknowledge", id.clone());
    let path = team.root.path().join("v6.sqlite");
    storage::backup(&team.db(), &path).unwrap();
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "DROP TABLE delivery_receipts; DROP INDEX sent_order; PRAGMA user_version=6;",
        )
        .unwrap();
    let db = storage::initialize(&path, false).unwrap();
    let upgraded = Store::new(path, db);
    let status = upgraded
        .call(&sha256(&team.code), "delivery", id)
        .unwrap()
        .data;
    assert_eq!(status["created_at"], msg["created_at"]);
    assert_eq!(status["read_at"], ack["read_at"]);
    assert!(status["delivered_at"].is_null());
}

#[test]
fn upgrades_version_four_with_referenced_participants_and_attachment_data() {
    let t = Team::new();
    let mut args = t.send_args();
    let file = t.ok(&t.code, "upload_image", t.upload_args())["attachment"]["id"].clone();
    let unshared = t.ok(&t.code, "upload_image", t.upload_args())["attachment"]["id"].clone();
    args["attachment_ids"] = json!([file]);
    let message = t.ok(&t.code, "send", args)["message"].clone();
    let device = t.ok(
        &t.owner,
        "invite_device",
        json!({"agent":"alice/team/review"}),
    );
    let path = t.root.path().join("live.sqlite");
    drop(t.store);
    // Recreate the previous column names and visibility constraint.
    let legacy = Connection::open(&path).unwrap();
    legacy.execute_batch(
        "PRAGMA foreign_keys=OFF;
         BEGIN;
         DROP VIEW paired_chats;
         DROP TRIGGER demote_admin_chats;
         DROP TRIGGER clear_chat_access;
         DROP TABLE chat_access;
         DROP VIEW agent_directory;
         DROP TRIGGER register_namespace;
         DROP INDEX live_namespaces;
         CREATE UNIQUE INDEX live_workspaces ON namespace_registry(namespace) WHERE deleted_by IS NULL;
         ALTER TABLE namespace_registry RENAME COLUMN namespace TO workspace;
         ALTER TABLE namespace_registry RENAME TO workspace_registry;
         ALTER TABLE retired_namespace_agents RENAME COLUMN namespace_id TO workspace_id;
         ALTER TABLE retired_namespace_agents RENAME TO retired_workspace_agents;
         ALTER TABLE retired_namespace_owners RENAME TO retired_workspace_owners;
         ALTER TABLE namespace_sequences RENAME COLUMN namespace TO workspace;
         ALTER TABLE namespace_sequences RENAME TO workspace_sequences;
         ALTER TABLE server_admins RENAME COLUMN namespace TO workspace;
         ALTER TABLE owners RENAME COLUMN namespace TO workspace;
         CREATE TRIGGER register_workspace AFTER INSERT ON owners BEGIN SELECT 1; END;
         CREATE TABLE original_agents(id INTEGER PRIMARY KEY, workspace TEXT, owner TEXT, name TEXT, visibility TEXT, active INTEGER, token_hash TEXT, deleted INTEGER);
         INSERT INTO original_agents SELECT id,namespace,owner,name,
             CASE visibility WHEN 'namespace' THEN 'workspace' ELSE visibility END AS visibility,
             active,token_hash,deleted FROM agents;
         DROP TABLE agents;
         ALTER TABLE original_agents RENAME TO agents;
         PRAGMA user_version=4;
         COMMIT;"
    ).unwrap();
    drop(legacy);
    let db = storage::initialize(&path, false).unwrap();
    assert!(
        !db.prepare("PRAGMA foreign_key_check")
            .unwrap()
            .exists([])
            .unwrap()
    );
    let store = Store::new(path.clone(), db);
    let reviewer = sha256(&t.review);
    assert_eq!(
        store
            .call(&sha256(&t.code), "identity", json!({}))
            .unwrap()
            .data["visibility"],
        "namespace"
    );
    store
        .call(
            &sha256(device["invitation"].as_str().unwrap()),
            "check_device",
            json!({"namespace":"team","agent":"alice/team/review"}),
        )
        .unwrap();
    let inbox = store.call(&reviewer, "inbox", json!({})).unwrap().data;
    assert_eq!(inbox["messages"][0], message);
    assert_eq!(
        store
            .call(&reviewer, "get_image", json!({"attachment_id":file}))
            .unwrap()
            .data["attachment"]["id"],
        file
    );
    let owner = sha256(&t.owner);
    let directory = store.call(&owner, "agents", json!({})).unwrap().data;
    let code = directory["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["agent"] == "alice/team/code")
        .unwrap();
    store
        .call(
            &owner,
            "delete_agent",
            json!({"name":"code","agent_id":code["agent_id"]}),
        )
        .unwrap();
    let check = Connection::open(path).unwrap();
    let mut image = check.prepare("SELECT 1 FROM images WHERE id=?").unwrap();
    assert!(image.exists([file.as_str().unwrap()]).unwrap());
    assert!(!image.exists([unshared.as_str().unwrap()]).unwrap());
}

#[test]
fn refuses_unrelated_or_unsafe_files() {
    let root = tempdir().unwrap();
    let file = root.path().join("db");
    assert!(storage::initialize(&file, false).is_err());
    suprowire::files::open(&file, true).unwrap();
    Connection::open(&file)
        .unwrap()
        .execute("CREATE TABLE unrelated(a)", [])
        .unwrap();
    assert_eq!(
        storage::initialize(&file, true).unwrap_err().code,
        "incompatible_database"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::{PermissionsExt, symlink};
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(
            storage::initialize(&file, true).unwrap_err().code,
            "unsafe_path"
        );
        let link = root.path().join("alias");
        symlink(&file, &link).unwrap();
        assert!(storage::initialize(&link, true).is_err());
    }
}

#[test]
fn files_share_the_image_acl_and_storage_without_enabling_previews() {
    use suprowire::attachment::{BINARY, Upload};
    let t = Team::new();
    let code = sha256(&t.code);
    let review = sha256(&t.review);
    let third = sha256(t.register(&t.owner, "third", "private"));
    let meta = Upload {
        filename: "příloha.png".into(),
        idempotency_key: "opaque-file".into(),
    };
    let bytes = b"\0not an image\xff";
    let uploaded = t.store.upload_file(&code, &meta, bytes).unwrap();
    let file = &uploaded["attachment"];
    let id = file["id"].as_str().unwrap();
    assert_eq!(file["mime_type"], BINARY);
    assert_eq!(file["sha256"], sha256(bytes));
    assert_eq!(
        t.store.upload_file(&code, &meta, bytes).unwrap()["replayed"],
        true
    );
    assert_eq!(
        t.store
            .upload_file(&code, &meta, b"other")
            .unwrap_err()
            .status,
        409
    );
    assert_eq!(t.store.get_file(&review, id).unwrap_err().status, 404);
    assert_eq!(t.store.get_file(&code, id).unwrap().1, bytes);
    assert_eq!(
        t.store.get_file(&sha256(&t.owner), id).unwrap_err().status,
        401
    );
    t.denied(&t.code, "get_image", json!({"attachment_id":id}), 404);

    let image = t.ok(&t.code, "upload_image", t.upload_args())["attachment"].clone();
    let mut args = t.send_args();
    args["attachment_ids"] = json!([id, image["id"]]);
    let msg = t.ok(&t.code, "send", args.clone());
    assert_eq!(msg["message"]["attachments"], json!([file, image]));
    assert_eq!(
        t.store.get_file(&review, id).unwrap(),
        (file.clone(), bytes.to_vec())
    );
    assert_eq!(t.store.get_file(&third, id).unwrap_err().status, 404);
    t.denied(&t.review, "get_image", json!({"attachment_id":id}), 404);
    args["to"] = json!("alice/team/code");
    args["attachment_ids"] = json!([id]);
    t.denied(&t.review, "send", args, 404);
    let (meta, data) = t
        .store
        .get_file(&review, image["id"].as_str().unwrap())
        .unwrap();
    assert_eq!(meta, image);
    assert_eq!(image["sha256"], sha256(&data));

    let db = t.db();
    let copy = t.root.path().join("backup");
    storage::backup(&db, &copy).unwrap();
    let backup = Store::new(copy.clone(), storage::initialize(&copy, false).unwrap());
    assert_eq!(backup.get_file(&review, id).unwrap().1, bytes);
    db.execute(
        "UPDATE images SET data=zeroblob(size_bytes) WHERE id=?",
        [id],
    )
    .unwrap();
    assert_eq!(
        t.store.get_file(&review, id).unwrap_err().code,
        "corrupt_file"
    );
    t.ok(&t.owner, "revoke", json!({"name":"review"}));
    assert_eq!(t.store.get_file(&review, id).unwrap_err().status, 401);
}

#[test]
fn file_validation_limits_and_shared_quota_apply_even_to_empty_files() {
    use suprowire::attachment::{MAX_BYTES, Upload};
    let t = Team::new();
    let code = sha256(&t.code);
    let mut meta = Upload {
        filename: "README".into(),
        idempotency_key: "file-key-0".into(),
    };
    assert_eq!(
        t.store
            .upload_file(&code, &meta, &vec![0; MAX_BYTES + 1])
            .unwrap_err()
            .status,
        413
    );
    for name in [
        "..",
        "x/y",
        "x\\y",
        "x\r\n.txt",
        "a\u{202e}.exe",
        " foo",
        "",
        &"a".repeat(161),
    ] {
        meta.filename = name.into();
        assert_eq!(
            t.store.upload_file(&code, &meta, b"").unwrap_err().status,
            400
        );
    }
    meta.filename = "README".into();
    let img = t.upload_args();
    t.ok(&t.code, "upload_image", img.clone());
    meta.idempotency_key = img["idempotency_key"].as_str().unwrap().into();
    assert_eq!(
        t.store.upload_file(&code, &meta, b"").unwrap_err().status,
        409
    );
    let db = t.db();
    db.execute("UPDATE images SET size_bytes=100*1024*1024", [])
        .unwrap();
    meta.idempotency_key = "fresh-file".into();
    assert_eq!(
        t.store.upload_file(&code, &meta, b"x").unwrap_err().code,
        "quota_exceeded"
    );
    for i in 0..31 {
        meta.idempotency_key = format!("empty-key-{i}");
        t.store.upload_file(&code, &meta, b"").unwrap();
    }
    assert_eq!(
        t.store.upload_file(&code, &meta, b"").unwrap()["replayed"],
        true
    );
    meta.idempotency_key = "over-limit".into();
    assert_eq!(
        t.store.upload_file(&code, &meta, b"").unwrap_err().code,
        "quota_exceeded"
    );
}

#[test]
fn device_invitations_are_single_use_owned_scoped_and_expiring() {
    let t = Team::new();
    let bob = t.member();
    let scope = json!({"agent":"alice/team/review"});
    let args = json!({"namespace":"team","agent":"alice/team/review","token":new_token().unwrap()});
    t.denied(&bob, "invite_device", scope.clone(), 403);
    t.denied(&t.review, "invite_device", scope.clone(), 401);
    t.denied(
        &t.owner,
        "invite_device",
        json!({"agent":"alice/team/missing"}),
        404,
    );
    let issue = || {
        t.ok(&t.owner, "invite_device", scope.clone())["invitation"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let expired = issue();
    t.db()
        .execute("UPDATE device_invitations SET expires=unixepoch()-1", [])
        .unwrap();
    assert_eq!(
        t.denied(&expired, "redeem_device", args.clone(), 403).code,
        "invalid_invitation"
    );
    let superseded = issue();
    let proof = issue();
    t.denied(&superseded, "redeem_device", args.clone(), 403);
    for (field, value) in [("namespace", "other"), ("agent", "alice/team/code")] {
        let mut wrong = args.clone();
        wrong[field] = json!(value);
        t.denied(&proof, "redeem_device", wrong, 403);
    }
    for key in [&t.owner, &t.review, &proof] {
        let mut reused = args.clone();
        reused["token"] = json!(key);
        t.denied(&proof, "redeem_device", reused, 409);
    }
    assert_eq!(
        t.ok(&proof, "redeem_device", args.clone())["agent"],
        scope["agent"]
    );
    t.denied(&proof, "redeem_device", args.clone(), 403);
    assert_eq!(
        t.denied(&t.review, "me", json!({}), 410).code,
        "agent_transferred"
    );
    assert_eq!(
        t.ok(args["token"].as_str().unwrap(), "me", json!({}))["role"],
        "agent"
    );
    let invalidated = issue();
    t.ok(
        &t.owner,
        "rotate",
        json!({"name":"review","token":new_token().unwrap()}),
    );
    t.denied(&invalidated, "redeem_device", args, 403);
}

#[test]
fn remote_recovery_requires_a_disabled_claim_and_expires_without_changing_roles() {
    let t = Team::new();
    let bob = t.member();
    let db = t.db();
    db.execute("INSERT INTO server_admins VALUES('team','alice')", [])
        .unwrap();
    let id = t.ok(&t.owner, "me", json!({}))["namespace_id"].clone();
    let target = json!({"namespace":"team","namespace_id":id,"owner":"bob"});
    let role = json!({"owner":"bob","role":"admin"});
    t.ok(&t.owner, "set_role", role);
    let server = |enabled| {
        t.ok(
            &t.owner,
            "server_role",
            json!({"owner":"bob","enabled":enabled}),
        );
    };
    server(true);
    for action in ["disable_member", "recover_member"] {
        t.denied(&t.owner, action, target.clone(), 403);
    }
    server(false);
    t.denied(&bob, "disable_member", target.clone(), 403);
    t.denied(&t.owner, "recover_member", target.clone(), 409);
    t.ok(&t.owner, "disable_member", target.clone());
    let recover = || {
        t.ok(&t.owner, "recover_member", target.clone())["invitation"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let restore = json!({"namespace":"team","owner":"bob","token":new_token().unwrap()});
    let expired = recover();
    let remaining: i64 = db
        .query_row(
            "SELECT expires-unixepoch() FROM owners WHERE namespace='team' AND owner='bob'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!((590..=600).contains(&remaining));
    db.execute("UPDATE owners SET expires=0 WHERE owner='bob'", [])
        .unwrap();
    t.denied(&expired, "restore", restore.clone(), 403);
    let revoked = recover();
    t.ok(&t.owner, "disable_member", target.clone());
    t.denied(&revoked, "restore", restore.clone(), 403);
    let valid = recover();
    t.denied(&valid, "enroll", restore.clone(), 403);
    assert_eq!(t.ok(&valid, "restore", restore.clone())["role"], "admin");
    t.denied(&valid, "restore", restore.clone(), 403);
    assert_eq!(
        t.ok(restore["token"].as_str().unwrap(), "me", json!({}))["server_admin"],
        false
    );
    t.denied(&bob, "me", json!({}), 401);
}

#[test]
fn confirmed_project_return_has_one_peer_and_expires_with_its_pairing() {
    let t = Team::new();
    let access = new_token().unwrap();
    let secret = new_token().unwrap();
    let name = suprowire::project_return_name(&sha256(&access));
    let args = json!({"name":name,"visibility":"private","creation_type":"automatic",
                    "project_for":"alice/team/code","token":secret});
    t.store
        .observe(&sha256(&t.code), "claude", Some(&sha256(&access)))
        .unwrap();
    t.denied(&access, "register", args.clone(), 401);
    t.ok(&access, "confirm_chat", json!({}));
    t.denied(&t.code, "register", args.clone(), 401);
    for (field, value) in [
        ("visibility", "namespace"),
        ("project_for", "alice/team/review"),
        ("name", "other"),
        ("creation_type", "manual"),
    ] {
        let mut bad = args.clone();
        bad[field] = json!(value);
        t.denied(&access, "register", bad, 401);
    }
    let registered = t.ok(&access, "register", args.clone());
    assert_eq!(t.ok(&access, "register", args.clone()), registered);
    let mut overwrite = args.clone();
    overwrite["token"] = json!(new_token().unwrap());
    t.denied(&access, "register", overwrite, 401);
    let peer = &registered["agent"];
    assert_eq!(
        t.ok(&secret, "identity", json!({}))["contacts"],
        json!([{"agent":"alice/team/code"}])
    );
    assert!(
        !t.ok(&t.code, "identity", json!({}))["contacts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["agent"] == *peer)
    );
    t.denied(&secret, "send", t.send_args(), 404);
    let mut direct = t.send_args();
    direct["to"] = peer.clone();
    t.denied(&t.code, "send", direct.clone(), 404);
    t.denied(&t.review, "send", direct, 404);
    t.denied(&secret, "agents", json!({}), 401);
    t.denied(
        &t.owner,
        "visibility",
        json!({"name":name,"visibility":"namespace"}),
        401,
    );
    t.denied(&t.owner, "invite_device", json!({"agent":peer}), 404);
    assert!(
        t.store
            .observe(
                &sha256(&secret),
                "claude",
                Some(&sha256(new_token().unwrap()))
            )
            .is_err()
    );
    let sent_file = t.ok(&secret, "upload_image", t.upload_args())["attachment"]["id"].clone();
    let draft = t.ok(&secret, "upload_image", t.upload_args())["attachment"]["id"].clone();
    let mut own = t.send_args();
    own["to"] = json!("alice/team/code");
    own["attachment_ids"] = json!([sent_file]);
    let message = t.ok(&secret, "send", own);
    t.ok(
        &t.code,
        "reply",
        json!({"thread_id":message["message"]["thread_id"],"body":"ok","idempotency_key":"return-reply"}),
    );
    t.ok(&access, "forget_chat", json!({}));
    assert_eq!(
        t.denied(&secret, "identity", json!({}), 410).code,
        "project_return_retired"
    );
    t.ok(&t.code, "get_image", json!({"attachment_id":sent_file}));
    assert!(
        !t.db()
            .prepare("SELECT 1 FROM images WHERE id=?")
            .unwrap()
            .exists([draft.as_str().unwrap()])
            .unwrap()
    );
    t.denied(&access, "register", args, 401);
    t.ok(&t.code, "identity", json!({}));
}

#[test]
fn return_credentials_never_revive_after_revocation_deletion_or_parent_rotation() {
    for action in ["revoke", "delete_agent", "rotate"] {
        let t = Team::new();
        let access = new_token().unwrap();
        let key = new_token().unwrap();
        let name = suprowire::project_return_name(&sha256(&access));
        t.store
            .observe(&sha256(&t.code), "codex", Some(&sha256(&access)))
            .unwrap();
        t.ok(&access, "confirm_chat", json!({}));
        let request = json!({"name":name,"token":key,"visibility":"private","creation_type":"automatic","project_for":"alice/team/code"});
        t.ok(&access, "register", request.clone());
        let id = t.ok(&key, "identity", json!({}))["agent_id"].clone();
        assert!(id.is_i64());
        t.ok(&key, "upload_image", t.upload_args());
        let args = match action {
            "revoke" => json!({"name":name}),
            "delete_agent" => json!({"name":name,"agent_id":id}),
            _ => json!({"name":"code","token":new_token().unwrap()}),
        };
        t.ok(&t.owner, action, args);
        assert_eq!(
            t.denied(&key, "me", json!({}), 410).code,
            "project_return_retired"
        );
        assert_eq!(
            t.db()
                .query_row("SELECT count(*) FROM images", [], |row| row
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
        if action == "rotate" {
            t.denied(&access, "register", request, 401);
        } else {
            t.ok(&t.code, "identity", json!({}));
            assert_eq!(
                t.denied(&access, "register", request, 410).code,
                "project_return_retired"
            );
        }
    }
}

#[test]
fn server_authority_is_bound_to_one_confirmed_receiver_not_a_mailbox_or_owner() {
    let t = Team::new();
    t.db()
        .execute("INSERT INTO server_admins VALUES('team','alice')", [])
        .unwrap();
    let owner = new_token().unwrap();
    let shop = t.ok(
        &t.owner,
        "create_namespace",
        json!({"namespace":"shop","token":owner}),
    );
    let mailbox = t.register(&owner, "code", "private");
    let other = t.register(&owner, "review", "private");
    let agent = "alice/shop/code";
    let target = json!({"agent":agent});
    let chat = new_token().unwrap();
    let observe = |key: &str| {
        t.store
            .observe(&sha256(&mailbox), "codex", Some(&sha256(key)))
    };
    observe(&chat).unwrap();
    t.denied(&t.owner, "chat_role", target.clone(), 404);
    t.denied(&mailbox, "confirm_chat", json!({}), 401);
    assert_eq!(
        t.ok(&chat, "confirm_chat", json!({}))["server_admin"],
        false
    );
    let status = t.ok(&t.owner, "chat_role", target.clone());
    let change =
        |enabled| json!({"agent":agent,"pairing_id":status["pairing_id"],"enabled":enabled});
    t.denied(&owner, "chat_role", change(true), 403);
    t.denied(&chat, "chat_role", change(true), 401);
    t.denied(
        &t.owner,
        "chat_role",
        json!({"agent":agent,"enabled":true}),
        400,
    );
    assert_eq!(t.ok(&t.owner, "chat_role", change(true))["changed"], true);
    assert_eq!(t.ok(&t.owner, "chat_role", change(true))["changed"], false);
    for key in [&mailbox, &other, &t.code] {
        t.denied(key, "namespaces", json!({}), 401);
    }
    t.denied(&owner, "namespaces", json!({}), 403);
    t.denied(&chat, "agents", json!({}), 401);
    t.denied(&chat, "inbox", json!({}), 401);
    t.denied(
        &chat,
        "rotate",
        json!({"name":"review","token":new_token().unwrap()}),
        401,
    );
    assert_eq!(t.ok(&owner, "me", json!({}))["server_admin"], false);
    assert_eq!(t.ok(&t.owner, "me", json!({}))["server_admin"], true);
    assert_eq!(t.ok(&chat, "me", json!({}))["server_admin"], true);
    assert_eq!(
        t.ok(&chat, "members", json!({"namespace":"team"}))["namespace"],
        "team"
    );
    assert_eq!(
        t.ok(&chat, "namespaces", json!({}))["namespaces"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let scratch = t.ok(
        &chat,
        "create_namespace",
        json!({"namespace":"temp","token":new_token().unwrap()}),
    );
    let deletion = |ns: &str, id: &Value| json!({"namespace":ns,"namespace_id":id});
    t.denied(
        &chat,
        "delete_namespace",
        deletion("team", &t.ok(&t.owner, "me", json!({}))["namespace_id"]),
        409,
    );
    t.ok(
        &chat,
        "delete_namespace",
        deletion("temp", &scratch["namespace_id"]),
    );
    t.ok(&t.owner, "chat_role", change(false));
    t.denied(&chat, "namespaces", json!({}), 401);
    t.ok(&t.owner, "chat_role", change(true));
    observe(&chat).unwrap();
    assert_eq!(t.ok(&chat, "me", json!({}))["server_admin"], true);
    assert!(observe(&other).is_err());
    assert_eq!(t.ok(&chat, "me", json!({}))["server_admin"], true);
    let next = new_token().unwrap();
    observe(&next).unwrap();
    t.denied(&chat, "me", json!({}), 401);
    assert_eq!(
        t.ok(&next, "confirm_chat", json!({}))["server_admin"],
        false
    );
    assert!(observe(&chat).is_err());
    t.denied(&t.owner, "chat_role", change(true), 409);
    let id = t.ok(&t.owner, "chat_role", target.clone())["pairing_id"].clone();
    t.ok(
        &t.owner,
        "chat_role",
        json!({"agent":agent,"pairing_id":id,"enabled":true}),
    );
    t.ok(
        &owner,
        "rename_agent",
        json!({"agent":agent,"agent_id":status["agent_id"],"new_name":"renamed"}),
    );
    t.ok(
        &t.owner,
        "rename_namespace",
        json!({"namespace":"shop","namespace_id":shop["namespace_id"],"new_name":"market"}),
    );
    let after = t.ok(&next, "me", json!({}));
    assert_eq!(after["agent"], "alice/market/renamed");
    assert_eq!(after["server_admin"], true);
    t.ok(
        &owner,
        "rotate",
        json!({"name":"renamed","token":new_token().unwrap()}),
    );
    t.denied(&next, "namespaces", json!({}), 401);
    t.denied(
        &t.owner,
        "chat_role",
        json!({"agent":"alice/market/renamed"}),
        404,
    );
    assert_eq!(t.ok(&t.owner, "me", json!({}))["server_admin"], true);
}

#[test]
fn losing_namespace_admin_removes_grants_and_cannot_revoke_the_last_owner() {
    let t = Team::new();
    t.db()
        .execute("INSERT INTO server_admins VALUES('team','alice')", [])
        .unwrap();
    let bob = t.member();
    let mailbox = t.register(&bob, "code", "private");
    let chat = new_token().unwrap();
    t.store
        .observe(&sha256(&mailbox), "claude", Some(&sha256(&chat)))
        .unwrap();
    t.ok(&chat, "confirm_chat", json!({}));
    let agent = "bob/team/code";
    let id = t.ok(&t.owner, "chat_role", json!({"agent":agent}))["pairing_id"].clone();
    let grant = json!({"agent":agent,"pairing_id":id,"enabled":true});
    t.denied(&t.owner, "chat_role", grant.clone(), 403);
    let admin = json!({"owner":"bob","role":"admin"});
    t.ok(&t.owner, "set_role", admin.clone());
    t.ok(&t.owner, "chat_role", grant.clone());
    t.denied(
        &chat,
        "server_role",
        json!({"owner":"alice","enabled":false}),
        409,
    );
    t.ok(&t.owner, "set_role", json!({"owner":"bob","role":"member"}));
    t.ok(&t.owner, "set_role", admin);
    t.denied(&chat, "namespaces", json!({}), 401);
    t.ok(&t.owner, "chat_role", grant);
    t.ok(&chat, "forget_chat", json!({}));
    t.denied(&chat, "me", json!({}), 401);
    t.denied(&t.owner, "chat_role", json!({"agent":agent}), 404);
}

#[test]
fn schema_seven_upgrade_does_not_confer_server_authority_on_any_receiver() {
    let t = Team::new();
    let path = t.root.path().join("v7.sqlite");
    storage::backup(&t.db(), &path).unwrap();
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "DROP VIEW paired_chats;
        DROP TRIGGER demote_admin_chats; DROP TRIGGER clear_chat_access;
        DROP TABLE chat_access; PRAGMA user_version=7;",
        )
        .unwrap();
    let db = storage::initialize(&path, false).unwrap();
    assert_eq!(
        db.query_row("SELECT count(*) FROM chat_access", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    let store = Store::new(path, db);
    store.observe(&sha256(&t.review), "codex", None).unwrap();
    assert_eq!(
        store
            .call(&sha256(&t.review), "me", json!({}))
            .unwrap()
            .data["role"],
        "agent"
    );
}

#[test]
fn return_tag_is_immutable_and_visible_only_in_the_initiators_inbox() {
    let t = Team::new();
    let mut args = t.send_args();
    let tag = Uuid::new_v4().to_string();
    args["return_id"] = json!(tag);
    let initial = t.ok(&t.code, "send", args.clone());
    let tid = &initial["message"]["thread_id"];
    assert_eq!(
        t.ok(&t.code, "send", args.clone())["message"]["thread_id"],
        *tid
    );
    args["return_id"] = json!(Uuid::new_v4().to_string());
    t.denied(&t.code, "send", args.clone(), 409);
    args["return_id"] = json!("not-an-id");
    t.denied(&t.code, "send", args, 400);
    assert!(
        !t.ok(&t.review, "inbox", json!({}))
            .to_string()
            .contains(&tag)
    );
    let mut reply = json!({"thread_id":tid,"body":"ok","idempotency_key":new_token().unwrap()});
    reply["return_id"] = json!(tag);
    t.denied(&t.review, "reply", reply.clone(), 400);
    reply.as_object_mut().unwrap().remove("return_id");
    for _ in 0..2 {
        reply["idempotency_key"] = json!(new_token().unwrap());
        assert!(
            !t.ok(&t.review, "reply", reply.clone())
                .to_string()
                .contains(&tag)
        );
    }
    let incoming = t.ok(&t.code, "inbox", json!({}));
    for message in incoming["messages"].as_array().unwrap() {
        assert_eq!(message["return_id"], tag);
    }
    assert!(
        !t.ok(&t.review, "thread", json!({"thread_id":tid}))
            .to_string()
            .contains(&tag)
    );
    let independent = t.ok(
        &t.review,
        "send",
        json!({"to":"code","body":tag,"idempotency_key":new_token().unwrap(),"return_id":tag}),
    );
    assert!(
        t.ok(&t.code, "inbox", json!({}))["messages"][2]
            .get("return_id")
            .is_none()
    );
    assert_ne!(*tid, independent["message"]["thread_id"]);
}

// These are opaque protocol fixtures. Cryptographic validation runs at the endpoints.
fn public_key(byte: u8) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode([byte; 3200])
}

fn sealed_send() -> Value {
    json!({
        "to":"review", "subject":"Encrypted message",
        "sealed_id":Uuid::new_v4().to_string(), "sealed_thread":Uuid::new_v4().to_string(),
        "body":format!("sw1.{}.{}.{}",public_key(1),public_key(2),"A".repeat(7600)),
        "idempotency_key":new_token().unwrap()
    })
}

#[test]
fn public_keys_follow_current_authentication_and_contact_visibility() {
    let t = Team::new();
    assert_eq!(super::protocol::operation("suprowire_keys"), "keys");
    t.denied(&t.owner, "keys", json!({}), 401);
    for invalid in [public_key(0), "x".repeat(4267), new_token().unwrap()] {
        t.denied(&t.review, "keys", json!({"public_key":invalid}), 400);
    }
    let hidden = t.register(&t.member(), "review", "private");
    t.denied(
        &hidden,
        "keys",
        json!({"to":"alice:code","public_key":public_key(3)}),
        404,
    );
    assert_eq!(t.ok(&hidden, "keys", json!({}))["public_key"], Value::Null);
    let registration = json!({"public_key":public_key(2)});
    let original = t.ok(&t.review, "identity", json!({}));
    assert_eq!(t.ok(&t.review, "identity", registration.clone()), original);
    let review = t.ok(&t.review, "keys", registration);
    assert_eq!(review["public_key"], public_key(2));
    assert_eq!(review["agent_id"], original["agent_id"]);
    assert_eq!(review["agent"], original["agent"]);
    for action in ["keys", "identity"] {
        let err = t.denied(&t.review, action, json!({"public_key":public_key(3)}), 409);
        assert_eq!(err.code, "key_changed");
    }
    let contact = || t.ok(&t.code, "keys", json!({"to":"review"}));
    assert_eq!(contact()["peer"], review);
    assert_eq!(contact()["public_key"], Value::Null);
    assert_eq!(
        t.denied(&t.code, "send", t.send_args(), 409).code,
        "encryption_required"
    );
    let next = new_token().unwrap();
    t.ok(&t.owner, "rotate", json!({"name":"review","token":next}));
    t.denied(&t.review, "keys", json!({}), 401);
    assert_eq!(contact()["peer"]["public_key"], Value::Null);
    // A previous receiver enrolled. Neither direction may fall back to plaintext.
    t.denied(&t.code, "send", t.send_args(), 409);
    let mut plain = t.send_args();
    plain["to"] = json!("code");
    t.denied(&next, "send", plain, 409);
    t.ok(&next, "keys", json!({"public_key":public_key(3)}));
    assert_eq!(contact()["peer"]["public_key"], public_key(3));
}

#[test]
fn sealed_messages_validate_ids_and_keys_and_replay_the_same_committed_bytes() {
    let t = Team::new();
    let mut legacy = t.send_args();
    legacy["body"] = json!("sw1.legacy.text.untouched");
    let old = t.ok(&t.code, "send", legacy.clone());
    assert!(old["message"].get("sealed").is_none());
    let keys = t.ok(
        &t.code,
        "keys",
        json!({"public_key":public_key(1),"to":"review"}),
    );
    let args = sealed_send();
    assert_eq!(
        t.denied(&t.code, "send", args.clone(), 409).code,
        "recipient_key_changed"
    );
    t.ok(&t.review, "keys", json!({"public_key":public_key(2)}));
    assert_eq!(t.ok(&t.code, "send", legacy)["replayed"], true);
    for (name, value) in [
        ("sealed_thread", Value::Null),
        ("sealed_id", Value::Null),
        ("sealed_id", json!("bad")),
        ("subject", json!("visible")),
        ("body", json!("sw1.invalid")),
        (
            "body",
            json!(format!("{}=", args["body"].as_str().unwrap())),
        ),
    ] {
        let mut bad = args.clone();
        bad[name] = value;
        t.denied(&t.code, "send", bad, 400);
    }
    let message = t.ok(&t.code, "send", args.clone())["message"].clone();
    assert_eq!(message["id"], args["sealed_id"]);
    assert_eq!(message["thread_id"], args["sealed_thread"]);
    assert_eq!(message["sealed"], true);
    assert_eq!(message["sender_id"], keys["agent_id"]);
    assert_eq!(message["recipient_id"], keys["peer"]["agent_id"]);
    for name in ["sealed_id", "sealed_thread"] {
        let mut changed = args.clone();
        changed[name] = json!(Uuid::new_v4().to_string());
        assert_eq!(
            t.denied(&t.code, "send", changed.clone(), 409).code,
            "idempotency_conflict"
        );
        changed["idempotency_key"] = json!(new_token().unwrap());
        assert_eq!(t.denied(&t.code, "send", changed, 409).code, "id_conflict");
    }
    let tid = &message["thread_id"];
    let thread = json!({"thread_id":tid});
    let other = t.register(&t.owner, "third", "private");
    t.denied(&other, "keys", thread.clone(), 404);
    t.denied(&t.code, "keys", json!({"thread_id":tid,"to":"review"}), 400);
    let sender = t.ok(&t.review, "keys", thread.clone());
    assert_eq!(sender["peer"]["public_key"], public_key(1));
    let mut reply = json!({"thread_id":tid,"body":"legacy","idempotency_key":new_token().unwrap()});
    t.denied(&t.review, "reply", reply.clone(), 409);
    reply["sealed_id"] = json!(Uuid::new_v4().to_string());
    reply["body"] = args["body"].clone();
    assert_eq!(
        t.denied(&t.review, "reply", reply.clone(), 409).code,
        "key_changed"
    );
    reply["body"] = json!(format!(
        "sw1.{}.{}.{}",
        public_key(2),
        public_key(3),
        "A".repeat(7600)
    ));
    assert_eq!(
        t.denied(&t.review, "reply", reply.clone(), 409).code,
        "recipient_key_changed"
    );
    reply["body"] = json!(format!(
        "sw1.{}.{}.{}",
        public_key(2),
        public_key(1),
        "A".repeat(150_000)
    ));
    let answer = t.ok(&t.review, "reply", reply.clone());
    assert_eq!(answer["message"]["id"], reply["sealed_id"]);
    assert_eq!(answer["message"]["sealed"], true);
    assert_eq!(
        t.ok(&t.review, "thread", json!({"thread_id":tid,"sw1":true}))["messages"][0],
        message
    );
    assert_eq!(
        t.ok(&t.code, "inbox", json!({"sw1":true}))["messages"][0],
        answer["message"]
    );
    t.ok(
        &t.owner,
        "rotate",
        json!({"name":"review","token":new_token().unwrap()}),
    );
    let replay = t.ok(&t.code, "send", args);
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["message"], message);
    assert_eq!(
        t.denied(&t.code, "send", sealed_send(), 409).code,
        "recipient_key_changed"
    );
}

#[test]
fn inbox_and_thread_require_explicit_sw1_support_before_showing_sealed_content() {
    let t = Team::new();
    let mut legacy = t.send_args();
    legacy["body"] = json!("sw1.legacy.text.untouched");
    let image = t.ok(&t.code, "upload_image", t.upload_args());
    legacy["attachment_ids"] = json!([image["attachment"]["id"]]);
    let old = t.ok(&t.code, "send", legacy);
    t.ok(&t.code, "keys", json!({"public_key":public_key(1)}));
    t.ok(&t.review, "keys", json!({"public_key":public_key(2)}));
    let upload = suprowire::attachment::Upload {
        filename: "sw1.bin".into(),
        idempotency_key: new_token().unwrap(),
    };
    let file = t
        .store
        .upload_file(&sha256(&t.code), &upload, b"opaque bytes")
        .unwrap();
    let mut args = sealed_send();
    args["attachment_ids"] = json!([file["attachment"]["id"]]);
    let sent = t.ok(&t.code, "send", args);
    let tid = &sent["message"]["thread_id"];
    for (action, mut request, index) in [
        ("inbox", json!({}), 1),
        ("thread", json!({"thread_id":tid}), 0),
    ] {
        let page = t.ok(&t.review, action, request.clone());
        let notice = &page["messages"][index];
        assert_eq!(notice["subject"], "SuproWire update required");
        let text = notice["body"].as_str().unwrap();
        assert!(text.contains("plugin") && text.contains("1.0") && text.contains("restart"));
        assert_eq!(notice["attachments"], json!([]));
        assert!(!page.to_string().contains("sw1.bin"));
        assert!(!page.to_string().contains(&public_key(1)));
        assert!(
            !page
                .to_string()
                .contains(file["attachment"]["id"].as_str().unwrap())
        );
        request["sw1"] = json!(false);
        assert_eq!(t.ok(&t.review, action, request.clone()), page);
        request["sw1"] = json!("true");
        t.denied(&t.review, action, request.clone(), 400);
        request["sw1"] = json!(true);
        let full = t.ok(&t.review, action, request);
        assert_eq!(full["messages"][index], sent["message"]);
        if action == "inbox" {
            assert_eq!(full["messages"][0], old["message"]);
        }
        let mut expected = full;
        for field in ["subject", "body", "attachments"] {
            expected["messages"][index][field] = notice[field].clone();
        }
        assert_eq!(page, expected);
    }
}

#[test]
fn sent_lookup_only_replays_retained_sealed_messages_to_the_sender() {
    let t = Team::new();
    let old = t.ok(&t.code, "send", t.send_args());
    t.ok(&t.code, "keys", json!({"public_key":public_key(1)}));
    t.ok(&t.review, "keys", json!({"public_key":public_key(2)}));
    let sent = t.ok(&t.code, "send", sealed_send());
    let lookup = json!({"sent_id":sent["message"]["id"]});
    let other = t.register(&t.owner, "third", "private");
    for token in [&t.review, &other] {
        assert_eq!(
            t.denied(token, "keys", lookup.clone(), 404).code,
            "not_found"
        );
    }
    t.denied(
        &t.code,
        "keys",
        json!({"sent_id":old["message"]["id"]}),
        404,
    );
    t.denied(&t.code, "keys", json!({"sent_id":"invalid"}), 400);
    for field in ["to", "thread_id", "attachment_id"] {
        let mut mixed = lookup.clone();
        mixed[field] = json!("review");
        t.denied(&t.code, "keys", mixed, 400);
    }
    t.ok(&t.owner, "revoke", json!({"name":"review"}));
    assert_eq!(
        t.ok(&t.code, "keys", lookup.clone())["message"],
        sent["message"]
    );
    let db = t.db();
    db.execute_batch("PRAGMA foreign_keys=ON; DELETE FROM messages;")
        .unwrap();
    assert_eq!(t.denied(&t.code, "keys", lookup, 404).code, "not_found");
}

#[test]
fn sealed_file_lookups_return_only_the_callers_latest_linked_envelope() {
    use suprowire::attachment::Upload;
    let t = Team::new();
    let file = |name: &str| {
        t.store.upload_file(
            &sha256(&t.code),
            &Upload {
                filename: name.into(),
                idempotency_key: new_token().unwrap(),
            },
            b"opaque bytes",
        )
    };
    let old = file("visible.txt").unwrap()["attachment"]["id"].clone();
    let mut plain = t.send_args();
    plain["attachment_ids"] = json!([old]);
    t.ok(&t.code, "send", plain);
    t.denied(&t.review, "keys", json!({"attachment_id":old}), 404);
    t.ok(&t.code, "identity", json!({"public_key":public_key(1)}));
    t.ok(&t.review, "keys", json!({"public_key":public_key(2)}));
    assert_eq!(file("visible.txt").unwrap_err().code, "encryption_required");
    t.denied(&t.code, "upload_image", t.upload_args(), 409);
    let mut letter = sealed_send();
    letter["attachment_ids"] = json!([old]);
    t.denied(&t.code, "send", letter, 409);
    let id = file("sw1.bin").unwrap()["attachment"]["id"].clone();
    let lookup = json!({"attachment_id":id});
    t.denied(&t.code, "keys", lookup.clone(), 404);
    t.denied(
        &t.code,
        "keys",
        json!({"attachment_id":id,"to":"review"}),
        400,
    );
    let third = t.register(&t.owner, "third", "private");
    let share = |target: &str| {
        let mut letter = sealed_send();
        letter["attachment_ids"] = json!([id]);
        letter["to"] = json!(target);
        t.ok(&t.code, "send", letter)["message"].clone()
    };
    share("review");
    let last = share("review");
    t.denied(&third, "keys", lookup.clone(), 404);
    t.ok(&third, "keys", json!({"public_key":public_key(2)}));
    let latest = share("third");
    assert_eq!(t.ok(&t.code, "keys", lookup.clone())["message"], latest);
    assert_eq!(t.ok(&t.review, "keys", lookup.clone())["message"], last);
    assert_eq!(t.ok(&third, "keys", lookup)["message"], latest);
}

#[test]
fn namespace_deletion_clears_public_keys_and_sealed_markers() {
    let t = Team::new();
    let db = t.db();
    db.execute("INSERT INTO server_admins VALUES('team','alice')", [])
        .unwrap();
    let owner = new_token().unwrap();
    let ns = t.ok(
        &t.owner,
        "create_namespace",
        json!({"namespace":"extra","token":owner}),
    );
    let code = t.register(&owner, "code", "private");
    let review = t.register(&owner, "review", "private");
    t.ok(&code, "keys", json!({"public_key":public_key(1)}));
    let record = t.ok(&review, "keys", json!({"public_key":public_key(2)}));
    let sent = t.ok(&code, "send", sealed_send());
    let thread = json!({"thread_id":sent["message"]["thread_id"]});
    t.ok(
        &owner,
        "delete_agent",
        json!({"name":"review","agent_id":record["agent_id"]}),
    );
    t.register(&owner, "review", "private");
    // A replacement with the same address cannot receive messages from an old thread.
    t.denied(&code, "keys", thread, 404);
    t.ok(
        &t.owner,
        "delete_namespace",
        json!({"namespace":"extra","namespace_id":ns["namespace_id"]}),
    );
    for table in ["agent_public_keys", "sealed_messages"] {
        assert!(
            !db.prepare(&format!("SELECT 1 FROM {table}"))
                .unwrap()
                .exists([])
                .unwrap()
        );
    }
}
