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
        json!("automatic"),
        json!("Manual"),
        json!(1),
        json!({"manual":null}),
    ] {
        args["creation_type"] = bad;
        t.denied(&t.owner, "register", args.clone(), 400);
    }
    args["creation_type"] = json!("generated");
    let registered = t.ok(&t.owner, "register", args.clone());
    assert_eq!(registered["creation_type"], "generated");
    assert_eq!(t.ok(&t.owner, "register", args.clone()), registered);
    args["creation_type"] = json!("manual");
    t.denied(&t.owner, "register", args, 409);

    let identity = t.ok(&token, "identity", json!({}));
    assert_eq!(identity["creation_type"], "generated");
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
        "generated"
    );
    let list = t.ok(&t.owner, "agents", json!({}));
    let found = list["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["agent"] == address["agent"])
        .unwrap();
    assert_eq!(found["creation_type"], "generated");
    assert_eq!(found["agent_id"], identity["agent_id"]);
    let reused = t.ok(
        &t.owner,
        "register",
        json!({"name":"qa","token":new_token().unwrap(),"creation_type":"generated"}),
    );
    assert_eq!(reused["creation_type"], "generated");
}

#[test]
fn an_owner_names_the_computer_of_each_chat() {
    let t = Team::new();
    let id = "0123456789abcdef0123456789abcdef";
    let report = |name: &str| {
        let header = suprowire::computer::header(id, name);
        t.store
            .observe(&sha256(&t.review), "codex", None, Some(&header))
            .unwrap();
    };
    let computer = || {
        t.ok(&t.owner, "agents", json!({}))["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["agent"] == "alice/team/review")
            .unwrap()["computer"]
            .clone()
    };
    assert!(computer().is_null());
    report("Josef’s MacBook");
    assert_eq!(computer(), json!({"id":id,"name":"Josef’s MacBook"}));
    assert_eq!(
        t.ok(
            &t.owner,
            "rename_computer",
            json!({"id":id,"name":" Studio\nMac "})
        ),
        json!({"computer":{"id":id,"name":"Studio Mac"},"changed":true})
    );
    // The computer reports the name it was given. A rename in Cloud lasts
    // until the computer reports a new name of its own.
    report("Studio Mac");
    assert_eq!(computer()["name"], "Studio Mac");
    t.db()
        .execute("UPDATE computers SET name='Cloud name' WHERE id=?", [id])
        .unwrap();
    report("Studio Mac");
    assert_eq!(computer()["name"], "Cloud name");
    report("Laptop");
    assert_eq!(computer()["name"], "Laptop");
    // Each owner names a bounded number of computers in a workspace.
    let other = |n: usize| format!("{n:032x}");
    for n in 0..99 {
        t.store
            .observe(
                &sha256(&t.review),
                "codex",
                None,
                Some(&suprowire::computer::header(&other(n), "Spare")),
            )
            .unwrap();
    }
    let count = || -> i64 {
        t.db()
            .query_row("SELECT count(*) FROM computers", [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(count(), 100);
    report("Laptop 2");
    assert_eq!(computer()["name"], "Laptop 2");
    // At the limit, computers that no address runs on any more make room,
    // including the one this address leaves.
    t.store
        .observe(
            &sha256(&t.review),
            "codex",
            None,
            Some(&suprowire::computer::header(&other(500), "New laptop")),
        )
        .unwrap();
    assert_eq!(count(), 1);
    assert_eq!(computer()["name"], "New laptop");
    // When chats run on 100 computers, a new one waits for an address to go.
    let db = t.db();
    for n in 0..99 {
        db.execute(
            "INSERT INTO agents(namespace,owner,name,visibility,active,creation_type)
             VALUES('team','alice',?,'private',1,'manual')",
            [format!("spare{n}")],
        )
        .unwrap();
        db.execute(
            "INSERT INTO receiver_computers VALUES(last_insert_rowid(),?)",
            [other(n)],
        )
        .unwrap();
        db.execute(
            "INSERT INTO computers VALUES('team','alice',?,'Spare','Spare')",
            [other(n)],
        )
        .unwrap();
    }
    let full = t.denied(
        &t.owner,
        "rename_computer",
        json!({"id":other(501),"name":"x"}),
        409,
    );
    assert_eq!(full.code, "too_many_computers");
    assert_eq!(count(), 100);
    // Every computer runs a chat. An address that moves to a new computer
    // frees the one it leaves.
    let spare = db
        .query_row(
            "SELECT token_hash FROM agents WHERE name='spare1'",
            [],
            |r| r.get::<_, Option<String>>(0),
        )
        .unwrap();
    assert_eq!(spare, None);
    let key = "spare1-key";
    db.execute("INSERT INTO issued_keys VALUES(?)", [sha256(key)])
        .unwrap();
    db.execute(
        "UPDATE agents SET token_hash=? WHERE name='spare1'",
        [sha256(key)],
    )
    .unwrap();
    t.store
        .observe(
            &sha256(key),
            "codex",
            None,
            Some(&suprowire::computer::header(&other(502), "Moved")),
        )
        .unwrap();
    let named = |id: String| {
        db.prepare("SELECT 1 FROM computers WHERE id=?")
            .unwrap()
            .exists([id])
            .unwrap()
    };
    assert!(!named(other(1)));
    assert!(named(other(502)));
    assert_eq!(
        db.query_row(
            "SELECT c.name FROM receiver_computers rc JOIN agents a ON a.id=rc.agent_id
             JOIN computers c ON c.id=rc.computer WHERE a.name='spare1'",
            [],
            |r| r.get::<_, String>(0),
        )
        .unwrap(),
        "Moved"
    );
    db.execute(
        "UPDATE agents SET active=0,deleted=1 WHERE name='spare0'",
        [],
    )
    .unwrap();
    t.ok(
        &t.owner,
        "rename_computer",
        json!({"id":other(501),"name":"Desk"}),
    );
    assert_eq!(count(), 100);
    db.execute_batch(
        "DELETE FROM receiver_computers WHERE agent_id IN (SELECT id FROM agents WHERE name GLOB 'spare*');
         DELETE FROM agents WHERE name GLOB 'spare*';",
    )
    .unwrap();
    report("Studio Mac");
    // A malformed report names nothing.
    t.store
        .observe(&sha256(&t.code), "claude", None, Some("not-a-computer"))
        .unwrap();
    // A contact shows its client, never its computer.
    assert_eq!(
        t.ok(&t.code, "identity", json!({}))["contacts"],
        json!([{"agent":"alice/team/review","client":"codex"}])
    );
    t.denied(&t.code, "rename_computer", json!({"id":id,"name":"x"}), 401);
    t.denied(
        &t.owner,
        "rename_computer",
        json!({"id":id.to_uppercase(),"name":"x"}),
        400,
    );
    t.denied(
        &t.owner,
        "rename_computer",
        json!({"id":id,"name":" "}),
        400,
    );
}

#[test]
fn computer_names_follow_their_workspace_and_receiver() {
    let t = Team::new();
    t.db()
        .execute("INSERT INTO server_admins VALUES('team','alice')", [])
        .unwrap();
    let id = "0123456789abcdef0123456789abcdef";
    let studio = suprowire::computer::header(id, "Studio Mac");
    let owner = new_token().unwrap();
    let shop = t.ok(
        &t.owner,
        "create_namespace",
        json!({"namespace":"shop","token":owner}),
    );
    let code = t.register(&owner, "code", "private");
    let report = |header: Option<&str>| {
        t.store
            .observe(&sha256(&code), "codex", None, header)
            .unwrap()
    };
    let named = |key: &str| t.ok(key, "agents", json!({}))["agents"][0]["computer"].clone();
    let rows = |ns: &str| -> i64 {
        t.db()
            .query_row(
                "SELECT count(*) FROM computers WHERE namespace=?",
                [ns],
                |r| r.get(0),
            )
            .unwrap()
    };
    report(Some(&studio));
    assert_eq!(named(&owner)["name"], "Studio Mac");
    // A renamed workspace keeps the names of its computers.
    t.ok(
        &t.owner,
        "rename_namespace",
        json!({"namespace":"shop","namespace_id":shop["namespace_id"],"new_name":"market"}),
    );
    assert_eq!(named(&owner)["name"], "Studio Mac");
    assert_eq!((rows("shop"), rows("market")), (0, 1));
    // A receiver without a valid report names no computer.
    for header in [None, Some("not-a-computer")] {
        report(header);
        assert!(named(&owner).is_null());
        report(Some(&studio));
        assert_eq!(named(&owner)["name"], "Studio Mac");
    }
    // A deleted workspace takes its names. A new one with the same name starts empty.
    t.ok(
        &t.owner,
        "delete_namespace",
        json!({"namespace":"market","namespace_id":shop["namespace_id"]}),
    );
    assert_eq!(rows("market"), 0);
    let again = new_token().unwrap();
    t.ok(
        &t.owner,
        "create_namespace",
        json!({"namespace":"market","token":again}),
    );
    t.register(&again, "code", "private");
    assert!(named(&again).is_null());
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
        13
    );
    let bytes = std::fs::read(copy).unwrap();
    for key in [&t.owner, &t.code, &t.review] {
        assert!(!bytes.windows(key.len()).any(|s| s == key.as_bytes()))
    }
}

#[test]
fn a_2_4_database_converts_once_and_retires_automatic_addresses() {
    let team = Team::new();
    let sent = team.ok(&team.code, "send", team.send_args());
    let automatic = team.register(&team.owner, "auto", "private");
    let reply = team.register(&team.owner, "reply", "private");
    // Unsent drafts. A retired address can never send its own.
    let retired_draft =
        team.ok(&automatic, "upload_image", team.upload_args())["attachment"]["id"].clone();
    let kept = team.ok(&team.code, "upload_image", team.upload_args())["attachment"]["id"].clone();
    let path = team.root.path().join("v12.sqlite");
    storage::backup(&team.db(), &path).unwrap();
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "UPDATE agents SET creation_type='automatic' WHERE name='auto';
             CREATE TABLE project_returns (pairing_id TEXT PRIMARY KEY,
                 parent_id INTEGER NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
                 agent_id INTEGER NOT NULL UNIQUE REFERENCES agents(id) ON DELETE CASCADE);
             INSERT INTO project_returns SELECT 'pairing',
                 (SELECT id FROM agents WHERE name='code'), (SELECT id FROM agents WHERE name='reply');
             CREATE TRIGGER retire_project_return AFTER DELETE ON chat_access BEGIN SELECT 1; END;
             PRAGMA user_version=12;",
        )
        .unwrap();
    let db = storage::initialize(&path, false).unwrap();
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        13
    );
    for table in ["project_returns", "retire_project_return"] {
        assert!(
            !db.prepare("SELECT 1 FROM sqlite_schema WHERE name=?")
                .unwrap()
                .exists([table])
                .unwrap()
        );
    }
    let retired: Vec<String> = db
        .prepare("SELECT name FROM agents WHERE deleted=1 ORDER BY name")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<std::result::Result<_, _>>()
        .unwrap();
    assert_eq!(retired, ["auto", "reply"]);
    let draft = |id: &Value| {
        db.prepare("SELECT 1 FROM images WHERE id=?")
            .unwrap()
            .exists([id.as_str().unwrap()])
            .unwrap()
    };
    assert!(!draft(&retired_draft));
    assert!(draft(&kept));
    let upgraded = Store::new(path.clone(), db);
    for key in [&automatic, &reply] {
        assert!(
            matches!(upgraded.call(&sha256(key), "me", json!({})), Err(e) if e.code == "agent_deleted")
        );
    }
    let inbox = upgraded
        .call(&sha256(&team.review), "inbox", json!({}))
        .unwrap()
        .data;
    assert_eq!(inbox["messages"][0]["id"], sent["message"]["id"]);
    drop(upgraded);
    // The conversion runs once. Reopening a 3.0 database changes nothing.
    storage::initialize(&path, false).unwrap();
}

#[test]
fn databases_older_than_2_4_are_refused() {
    let team = Team::new();
    for version in [4, 7, 11] {
        let path = team.root.path().join(format!("v{version}.sqlite"));
        storage::backup(&team.db(), &path).unwrap();
        Connection::open(&path)
            .unwrap()
            .pragma_update(None, "user_version", version)
            .unwrap();
        assert_eq!(
            storage::initialize(&path, false).unwrap_err().code,
            "incompatible_database"
        );
    }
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
    let computer = || {
        t.ok(&t.owner, "agents", json!({}))["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["agent"] == "alice/team/review")
            .unwrap()["computer"]
            .clone()
    };
    let laptop = suprowire::computer::header("0123456789abcdef0123456789abcdef", "Laptop");
    t.store
        .observe(&sha256(&t.review), "codex", None, Some(&laptop))
        .unwrap();
    assert_eq!(computer()["name"], "Laptop");
    assert_eq!(
        t.ok(&proof, "redeem_device", args.clone())["agent"],
        scope["agent"]
    );
    // The address moved. Its old computer's name no longer describes it.
    assert!(computer().is_null());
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
            .observe(&sha256(&mailbox), "codex", Some(&sha256(key)), None)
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
        .observe(&sha256(&mailbox), "claude", Some(&sha256(&chat)), None)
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
        t.ok(&t.review, "thread", json!({"thread_id":tid}))["messages"][0],
        message
    );
    assert_eq!(
        t.ok(&t.code, "inbox", json!({}))["messages"][0],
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
fn inbox_and_thread_return_sealed_content_unchanged_to_3_0_clients() {
    let t = Team::new();
    let mut legacy = t.send_args();
    legacy["body"] = json!("sw1.legacy.text.untouched");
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
        assert_eq!(page["messages"][index], sent["message"]);
        if action == "inbox" {
            assert_eq!(page["messages"][0], old["message"]);
        }
        // The 2.x opt-in flag is gone with the clients that needed it.
        request["sw1"] = json!(true);
        t.denied(&t.review, action, request, 400);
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
