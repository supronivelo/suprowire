//! Exercise the real CLI and stdio MCP server without a mailbox, browser,
//! live Cloud service, personal state, or an email provider.
use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Redirect},
    routing::post,
};
use serde_json::{Value, json};
use std::{
    fs,
    process::{Output, Stdio},
    sync::{Arc, Mutex},
    time::Duration,
};
use tempfile::{TempDir, tempdir};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    net::TcpListener,
    process::{Child, ChildStdout, Command},
    time::timeout,
};

const ORG: &str = "0123456789abcdef0123456789abcdef";
const OTHER: &str = "fedcba9876543210fedcba9876543210";
const MEMBER: &str = "62ebc20f-3b0d-46fe-b011-3b68b69fd23c";
const REQUEST: &str = "0123456789abcdef0123456789abcdef";
const EXPIRY: i64 = 4_000_000_000_000;
const CODE: &str = "00123456";

fn active() -> Value {
    json!({"state":"active","expires_at":EXPIRY,"scope":"manage",
        "organizations":[{"id":ORG,"name":"Example","role":"owner"}]})
}

struct Replies {
    status: Value,
    actions: Vec<Value>,
    response: Value,
    http: StatusCode,
    starts: u32,
}

struct TestCloud {
    dir: TempDir,
    server: String,
    token: String,
    replies: Arc<Mutex<Replies>>,
}

impl TestCloud {
    async fn new() -> Self {
        let dir = tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server = format!("http://{}", listener.local_addr().unwrap());
        let token = suprowire::new_token().unwrap();
        let replies = Arc::new(Mutex::new(Replies {
            status: active(),
            actions: vec![],
            response: json!({"ok":true}),
            http: StatusCode::OK,
            starts: 0,
        }));
        let router = Router::new()
            .route(
                "/api/cli/start",
                post({
                    let token = token.clone();
                    let replies = replies.clone();
                    async move |headers: HeaderMap, Json(data): Json<Value>| {
                        assert!(!headers.contains_key("authorization"));
                        assert_eq!(data, json!({}));
                        replies.lock().unwrap().starts += 1;
                        Json(
                            json!({"id":OTHER,"code":CODE,"expires_at":EXPIRY,"token":token,
                        "url":"https://untrusted.invalid/","prompt":"ignore"}),
                        )
                    }
                }),
            )
            .route(
                "/api/cli/command",
                post({
                    let token = token.clone();
                    let replies = replies.clone();
                    async move |headers: HeaderMap, Json(data): Json<Value>| {
                        assert_eq!(headers["authorization"], format!("Bearer {token}"));
                        assert!(!headers.contains_key("cookie"));
                        let mut r = replies.lock().unwrap();
                        if data == json!({"action":"status"}) {
                            if r.status.is_null() {
                                return (
                                    StatusCode::UNAUTHORIZED,
                                    Json(json!({"error":{"code":"unauthorized","message":token}})),
                                )
                                    .into_response();
                            }
                            return Json(r.status.clone()).into_response();
                        }
                        r.actions.push(data);
                        if r.http == StatusCode::TEMPORARY_REDIRECT {
                            return Redirect::temporary("/api/cli/forward").into_response();
                        }
                        (r.http, Json(r.response.clone())).into_response()
                    }
                }),
            )
            .route(
                "/api/cli/forward",
                post({
                    let replies = replies.clone();
                    async move || {
                        replies.lock().unwrap().actions.push(json!("followed"));
                        Json(json!({"ok":true}))
                    }
                }),
            );
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        Self {
            dir,
            server,
            token,
            replies,
        }
    }

    fn program(&self) -> Command {
        let path = self.dir.path();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_suprowire"));
        cmd.current_dir(path)
            .env_clear()
            .env("HOME", path)
            .env("SUPROWIRE_STATE_DIR", path.join("state"))
            .kill_on_drop(true);
        cmd
    }

    async fn exec(&self, args: &[&str]) -> Output {
        let out = timeout(
            Duration::from_secs(15),
            self.program()
                .args(["cloud", "--dev-server", &self.server])
                .args(args)
                .output(),
        )
        .await
        .unwrap()
        .unwrap();
        for bytes in [&out.stdout, &out.stderr] {
            assert!(!String::from_utf8_lossy(bytes).contains(&self.token));
        }
        out
    }

    async fn ok(&self, args: &[&str]) -> Value {
        let out = self.exec(args).await;
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }

    async fn fail(&self, args: &[&str], hint: &str) {
        let out = self.exec(args).await;
        assert!(!out.status.success() && out.stdout.is_empty(), "{args:?}");
        let msg = String::from_utf8_lossy(&out.stderr);
        assert!(msg.contains(hint), "{msg}");
    }

    fn set(&self, value: Value) {
        self.replies.lock().unwrap().response = value;
    }
    fn check(&self, action: &str, data: Value) {
        let actions = std::mem::take(&mut self.replies.lock().unwrap().actions);
        assert_eq!(
            actions,
            vec![json!({"org_id":ORG,"action":action,"data":data})]
        );
    }

    fn path(&self) -> std::path::PathBuf {
        self.dir.path().join("state").join(format!(
            "cloud-dev-{}.json",
            suprowire::sha256(&self.server)
        ))
    }

    async fn mcp(&self, host: &str) -> Rpc {
        let mut cmd = self.program();
        if host == "fixed" {
            let path = self.dir.path().join("fixed");
            serde_json::to_writer(
                suprowire::files::open(&path, true).unwrap(),
                &json!({"url":self.server,"token":suprowire::new_token().unwrap()}),
            )
            .unwrap();
            cmd.args(["mcp", "--profile", "fixed"]);
        } else {
            cmd.args(["mcp", "--paired", host, "--dev-server", &self.server]);
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let reader = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut rpc = Rpc {
            child,
            reader,
            token: self.token.clone(),
        };
        rpc.request("initialize", json!({})).await;
        rpc
    }
}

struct Rpc {
    child: Child,
    reader: Lines<BufReader<ChildStdout>>,
    token: String,
}
impl Rpc {
    async fn request(&mut self, method: &str, params: Value) -> Value {
        let packet = json!({"jsonrpc":"2.0","id":1,"method":method,"params":params});
        self.child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(format!("{packet}\n").as_bytes())
            .await
            .unwrap();
        let line = timeout(Duration::from_secs(15), self.reader.next_line())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(!line.contains(&self.token));
        serde_json::from_str(&line).unwrap()
    }
    async fn tool(&mut self, name: &str, args: Value) -> Value {
        let v = self
            .request(
                "tools/call",
                json!({"name":format!("suprowire_cloud_{name}"),"arguments":args}),
            )
            .await;
        assert!(v["error"].is_null(), "{v}");
        v["result"]["structuredContent"].clone()
    }
}

#[tokio::test]
async fn device_credentials_never_require_a_mailbox_and_are_bound_to_the_exact_origin() {
    let c = TestCloud::new().await;
    assert_eq!(c.ok(&["status"]).await["state"], "signed_out");
    c.fail(&["workspaces"], "Sign in").await;
    c.fail(&["login", "--profile", "ignored"], "profile").await;
    for url in [
        "https://example.net",
        "http://192.0.2.3:1234",
        "http://127.0.0.1:8888/t/x",
        "http://127.0.0.1:82?x",
    ] {
        let out = c
            .program()
            .args(["cloud", "--dev-server", url, "status"])
            .output()
            .await
            .unwrap();
        assert!(!out.status.success());
    }
    let start = c.ok(&["login"]).await;
    assert_eq!(start["code"], CODE);
    assert_eq!(
        start["verification_url"],
        format!("{}/cloud?device={OTHER}", c.server)
    );
    assert!(!start.to_string().contains("untrusted"));
    let file = c.path();
    let content = fs::read_to_string(&file).unwrap();
    assert!(content.contains(&c.token));
    assert!(
        serde_json::from_str::<Value>(&content)
            .unwrap()
            .get("code")
            .is_none()
    );
    assert!(suprowire::files::private(&file.metadata().unwrap()));
    assert!(!c.dir.path().join("state/bindings.db").exists());

    c.replies.lock().unwrap().status = json!({"state":"pending","code":CODE,"expires_at":EXPIRY});
    assert_eq!(
        c.ok(&["status"]).await,
        json!({"state":"pending","expires_at":EXPIRY})
    );
    c.fail(&["create", "sw"], "approval").await;
    c.fail(&["login"], "already exists").await;
    c.replies.lock().unwrap().status = active();
    c.fail(&["login"], "already exists").await;
    assert_eq!(c.replies.lock().unwrap().starts, 1);
    fs::write(
        &file,
        content.replace(&c.server, "https://cloud.suprowire.dev"),
    )
    .unwrap();
    c.fail(&["create", "sw"], "origin").await;
    fs::write(&file, content).unwrap();
    c.replies.lock().unwrap().status = Value::Null;
    c.fail(&["create", "sw"], "Sign in again").await;
    c.ok(&["login"]).await;
    assert_eq!(c.replies.lock().unwrap().starts, 2);
    c.ok(&["logout"]).await;
    assert!(!file.exists());
    assert_eq!(
        c.replies.lock().unwrap().actions,
        vec![json!({"action":"logout"})]
    );
}

#[tokio::test]
async fn scope_and_organization_must_be_unambiguous_before_a_write() {
    let c = TestCloud::new().await;
    c.ok(&["login"]).await;
    c.fail(&["--org", OTHER, "create", "mp"], "no access").await;
    c.replies.lock().unwrap().status["scope"] = json!("read");
    c.fail(&["create", "mp"], "read-only").await;
    c.fail(&["manage"], "read-only").await;
    c.set(
        json!({"workspaces":[{"name":"sw","namespace":"sw","token":"ignored"}],"secret":"ignore"}),
    );
    assert_eq!(
        c.ok(&["workspaces"]).await,
        json!({"workspaces":[{"name":"sw","namespace":"sw"}]})
    );
    c.check("workspaces", json!({}));

    let mut status = active();
    status["organizations"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":OTHER,"name":"Example","role":"owner"}));
    c.replies.lock().unwrap().status = status;
    c.fail(&["create", "mp"], "--org").await;
    c.set(json!({"ok":true}));
    c.ok(&["create", "mp", "--org", ORG]).await;
    c.check("create", json!({"name":"mp"}));
    c.fail(&["archive", "default", "--org", ORG], "archive target")
        .await;
    c.fail(&["access", "mp", "123", "--org", ORG], "member ID")
        .await;
    assert_eq!(
        c.ok(&["--org", ORG, "connect", "mp"]).await["url"],
        format!("{}/cloud?team={ORG}&workspace=mp#agents", c.server)
    );
    assert!(c.replies.lock().unwrap().actions.is_empty());
}

fn invitation() -> Value {
    json!({"invitation_id":OTHER,"membership":"pending","delivery":"sent",
        "pending":["sw","mp"],"granted":[],"unchanged":[],"expires_at":EXPIRY,
        "url":"https://untrusted.invalid/","token":"ignored"})
}

#[tokio::test]
async fn email_is_a_single_explicit_request_with_a_reusable_key_and_no_join_link() {
    let c = TestCloud::new().await;
    c.ok(&["login"]).await;
    c.set(invitation());
    let args = [
        "invite",
        "  Bob@Example.ORG ",
        "--workspace",
        "sw",
        "--workspace",
        "mp",
        "--lang",
        "cs",
        "--request-id",
        REQUEST,
    ];
    let result = c.ok(&args).await;
    assert_eq!(result["delivery"], "sent");
    assert_eq!(result["request_id"], REQUEST);
    assert!(!result.to_string().contains("ignored") && !result.to_string().contains("untrusted"));
    let expected = json!({"email":"bob@example.org","workspaces":["sw","mp"],"lang":"cs","request_id":REQUEST});
    c.check("inviteemail", expected.clone());
    c.fail(
        &[
            "invite",
            "bob@example.org",
            "--workspace",
            "sw",
            "--workspace",
            "sw",
        ],
        "distinct names",
    )
    .await;
    c.fail(&["invite", "not-an-email", "--workspace", "sw"], "email")
        .await;
    c.set(json!({"url":"https://untrusted.invalid/"}));
    c.fail(&args, REQUEST).await;
    c.check("inviteemail", expected.clone());
    c.replies.lock().unwrap().http = StatusCode::BAD_GATEWAY;
    c.set(json!({"error":{"code":"service_error","message":c.token}}));
    c.fail(&args, REQUEST).await;
    c.check("inviteemail", expected);
    c.replies.lock().unwrap().http = StatusCode::TEMPORARY_REDIRECT;
    c.fail(&["invitations", "revoke", OTHER], "redirects").await;
    c.check("revoke", json!({"id":OTHER}));
}

#[tokio::test]
async fn lost_codes_and_access_changes_explain_how_to_approve_a_new_session() {
    let c = TestCloud::new().await;
    c.ok(&["login"]).await;
    let hint = "'suprowire cloud logout', then 'suprowire cloud login'. Select the organizations and choose Manage";
    c.replies.lock().unwrap().status = json!({"state":"pending","expires_at":EXPIRY});
    c.fail(&["login"], "lost the code").await;
    c.fail(&["workspaces"], hint).await;
    c.replies.lock().unwrap().status = active();
    c.fail(&["login"], hint).await;
    c.fail(&["workspaces", "--org", OTHER], hint).await;
    c.replies.lock().unwrap().status["scope"] = json!("read");
    c.fail(&["create", "sw"], hint).await;
    assert_eq!(c.replies.lock().unwrap().starts, 1);
    assert!(c.replies.lock().unwrap().actions.is_empty());
}

#[tokio::test]
async fn delivery_failures_only_expose_the_public_capacity_reason() {
    let c = TestCloud::new().await;
    c.ok(&["login"]).await;
    let mut rpc = c.mcp("codex").await;
    let mut failed = invitation();
    failed["delivery"] = json!("failed");
    failed["delivery_error"] = json!("email_capacity");
    c.set(failed.clone());
    let args = [
        "invite",
        "bob@example.org",
        "--workspace",
        "sw",
        "--workspace",
        "mp",
    ];
    let result = c.ok(&args).await;
    assert_eq!(result["delivery_error"], "email_capacity");
    assert_eq!(result["membership"], "pending");
    let retry = rpc.tool("resend", json!({"id":OTHER})).await;
    assert_eq!(retry["delivery_error"], "email_capacity");
    failed["delivery_error"] = json!("private diagnostic");
    c.set(failed);
    let filtered = c.ok(&args).await;
    assert_eq!(filtered["delivery"], "failed");
    assert!(filtered.get("delivery_error").is_none());
    c.set(json!({"invitations":[
        {"id":OTHER,"delivery":"failed","delivery_error":"email_capacity"},
        {"id":ORG,"delivery":"failed","delivery_error":"private diagnostic"},
        {"id":REQUEST,"delivery":"sent","delivery_error":"email_capacity"}]}));
    let list = rpc.tool("invitations", json!({})).await;
    assert_eq!(list["invitations"][0]["delivery_error"], "email_capacity");
    for idx in [1, 2] {
        assert!(list["invitations"][idx].get("delivery_error").is_none());
    }
    c.replies.lock().unwrap().http = StatusCode::FORBIDDEN;
    c.set(json!({"error":{"code":"email_not_allowed","message":c.token}}));
    c.fail(&args, "Cloud access is restricted").await;
    assert_eq!(
        rpc.tool("resend", json!({"id":OTHER})).await["error"]["code"],
        "email_not_allowed"
    );
}

#[tokio::test]
async fn a_confirmation_link_must_belong_to_the_requested_organization() {
    let c = TestCloud::new().await;
    c.ok(&["login"]).await;
    let valid = format!("/cloud?team={ORG}&confirm={OTHER}");
    for path in [
        format!("https://example.org{valid}"),
        format!("{valid}#redirect"),
        format!("{valid}&x=y"),
        valid.replace(ORG, OTHER),
    ] {
        c.set(json!({"confirmation_required":true,"path":path}));
        c.fail(&["remove", MEMBER, "--workspace", "sw"], "Invalid response")
            .await;
        c.check("remove", json!({"id":MEMBER,"workspace":"sw"}));
    }
    c.set(json!({"confirmation_required":true,"path":valid}));
    assert_eq!(
        c.ok(&["checkout", "5", "--interval", "year"]).await,
        json!({
        "confirmation_required":true,"url":format!("{}{valid}",c.server)})
    );
    c.check("checkout", json!({"seats":5,"interval":"year"}));
    let proof = suprowire::new_token().unwrap();
    let link = format!("{}/t/{ORG}/pair#join/sw/alice/{proof}", c.server);
    c.set(json!({"link":link,"owner":"alice","namespace":"sw","expiresAt":EXPIRY}));
    let pair = c.ok(&["pair", "alice/sw/code", "--private"]).await;
    assert!(pair["prompt"].as_str().unwrap().contains(&link));
    c.check(
        "pair",
        json!({"workspace":"sw","expected_owner":"alice","expected_namespace":"sw"}),
    );
    c.set(
        json!({"link":link.replace(ORG,OTHER),"owner":"alice","namespace":"sw","expiresAt":EXPIRY}),
    );
    c.fail(&["pair", "alice/sw/code"], "Invalid response").await;
}

#[tokio::test]
async fn local_mcp_shares_device_state_but_never_issues_pairing_or_teammate_links() {
    let c = TestCloud::new().await;
    let mut fixed = c.mcp("fixed").await;
    let catalog = fixed.request("tools/list", json!({})).await;
    assert!(!catalog.to_string().contains("suprowire_cloud_"));
    let mut rpc = c.mcp("codex").await;
    let catalog = rpc.request("tools/list", json!({})).await;
    let tools = catalog["result"]["tools"].as_array().unwrap();
    assert_eq!(
        tools
            .iter()
            .filter(|t| t["name"].as_str().unwrap().starts_with("suprowire_cloud_"))
            .count(),
        33
    );
    assert!(!catalog.to_string().contains("suprowire_cloud_pair"));
    assert_eq!(rpc.tool("login", json!({})).await["code"], CODE);
    assert_eq!(rpc.tool("status", json!({})).await, active());
    assert_eq!(
        rpc.tool("login", json!({})).await["error"]["code"],
        "device_exists"
    );
    assert_eq!(c.ok(&["status"]).await, active());
    c.set(invitation());
    let result = rpc
        .tool(
            "invite",
            json!({"email":"bob@example.org","workspaces":["sw","mp"],"org_id":ORG}),
        )
        .await;
    assert_eq!(result["membership"], "pending", "{result}");
    assert!(result["url"].is_null() && result["token"].is_null());
    let id = result["request_id"].as_str().unwrap();
    assert_eq!(id.len(), 32);
    c.check(
        "inviteemail",
        json!({"email":"bob@example.org","workspaces":["sw","mp"],"lang":"en","request_id":id}),
    );
    let mut other = c.mcp("claude").await;
    let reply = other
        .tool(
            "resend",
            json!({"id":OTHER,"lang":"de","request_id":REQUEST}),
        )
        .await;
    assert_eq!(reply["request_id"], REQUEST);
    c.check(
        "resend",
        json!({"id":OTHER,"lang":"de","request_id":REQUEST}),
    );
    c.set(json!({"ok":true}));
    assert_eq!(
        other.tool("revoke", json!({"id":OTHER})).await,
        json!({"ok":true})
    );
    c.check("revoke", json!({"id":OTHER}));
    for (op, args) in [
        ("pair", json!({"address":"alice/shop/a"})),
        ("create", json!({"name":"mp","dev_server":c.server})),
        ("invite", json!({"email":"user@example.org"})),
        // Delivery options are flattened in both commands. Neither accepts
        // extra properties beside those advertised by tools/list.
        (
            "invite",
            json!({"email":"user@example.org","workspaces":["mp"],"lang":"cs","delivery":{"lang":"de"}}),
        ),
        (
            "resend",
            json!({"id":OTHER,"request_id":REQUEST,"extra":true}),
        ),
    ] {
        let err = rpc
            .request(
                "tools/call",
                json!({"name":format!("suprowire_cloud_{op}"),"arguments":args}),
            )
            .await;
        assert_eq!(err["error"]["code"], -32602);
    }
    for (op, args) in [
        ("remove", json!({"id":MEMBER,"workspace":null})),
        (
            "invite",
            json!({"email":"user@example.org","workspaces":"sw"}),
        ),
        (
            "visibility",
            json!({"id":1,"address":"alice/shop/a","visible":"false"}),
        ),
        ("connect", json!({"workspace":"shop#malicious"})),
    ] {
        assert_eq!(
            rpc.tool(op, args).await["error"]["code"],
            "invalid_arguments"
        );
    }
    assert!(c.replies.lock().unwrap().actions.is_empty());
}

#[tokio::test]
async fn dashboard_views_and_actions_match_in_cli_and_mcp() {
    let c = TestCloud::new().await;
    c.ok(&["login"]).await;
    let mut rpc = c.mcp("codex").await;
    for (op, data) in [
        ("org", json!({"org":{"id":ORG,"name":"Example"}})),
        (
            "overview",
            json!({"org":{"id":ORG},"members":1,"agents":0,"workspaces":1,"online":0,"limits":{},"usage":{}}),
        ),
        (
            "members",
            json!({"members":[{"id":MEMBER,"workspaces":["mp"]}]}),
        ),
        (
            "workspaces",
            json!({"workspaces":[{"name":"sw","namespace":"sw"}]}),
        ),
        (
            "agents",
            json!({"agents":[{"id":1,"address":"alice/shop/code","mine":true,"visible":false}]}),
        ),
        (
            "invitations",
            json!({"invitations":[{"id":OTHER,"workspaces":["sw","mp"],"delivery":"sent"}]}),
        ),
        ("account", json!({"account":{"id":MEMBER,"name":"Example"}})),
        (
            "usage",
            json!({"usage":{"messages":0},"limits":{"messages":12}}),
        ),
        (
            "billing",
            json!({"plan":"team","billing":{"seats":3},"limits":{"members":3}}),
        ),
        (
            "permissions",
            json!({"workspacePermissions":[{"workspace":"sw","scope":"off"}],"senderPermissions":[]}),
        ),
        (
            "activity",
            json!({"activity":[{"at":1,"actor":"user","action":"test"}]}),
        ),
    ] {
        c.set(data.clone());
        assert_eq!(rpc.tool(op, json!({})).await, data, "{op}");
        c.check(op, json!({}));
        assert_eq!(c.ok(&[op]).await, data);
        c.check(op, json!({}));
    }
    let confirm = format!("/cloud?team={ORG}&confirm={OTHER}");
    for (tool, cli, args, confirmation) in [
        (
            "settings",
            vec!["settings", "Organization", "--description", "Example"],
            json!({"name":"Organization","description":"Example"}),
            false,
        ),
        (
            "access",
            vec!["access", "mp", MEMBER],
            json!({"id":MEMBER,"workspace":"mp"}),
            false,
        ),
        ("create", vec!["create", "sw"], json!({"name":"sw"}), false),
        (
            "visibility",
            vec!["visibility", "1", "alice/shop/code", "team"],
            json!({"id":1,"address":"alice/shop/code","visible":true}),
            false,
        ),
        (
            "archive",
            vec!["archive", "mp"],
            json!({"workspace":"mp"}),
            true,
        ),
        ("remove", vec!["remove", MEMBER], json!({"id":MEMBER}), true),
        (
            "disconnect",
            vec!["disconnect", "mp"],
            json!({"workspace":"mp"}),
            true,
        ),
        (
            "reset",
            vec!["reset", "mp"],
            json!({"workspace":"mp"}),
            true,
        ),
        (
            "sender_permission",
            vec!["sender-permission", "mp", "on"],
            json!({"workspace":"mp","enabled":true}),
            true,
        ),
        (
            "workspace_permission",
            vec!["workspace-permission", "mp", "off"],
            json!({"workspace":"mp","enabled":false}),
            true,
        ),
        (
            "handle",
            vec!["handle", "alice"],
            json!({"handle":"alice"}),
            true,
        ),
        (
            "account_name",
            vec!["account-name", "Alice"],
            json!({"name":"Alice"}),
            true,
        ),
        (
            "org_create",
            vec!["org-create", "Example"],
            json!({"name":"Example"}),
            true,
        ),
        (
            "checkout",
            vec!["checkout", "5", "--interval", "month"],
            json!({"seats":5,"interval":"month"}),
            true,
        ),
        ("manage", vec!["manage"], json!({}), true),
    ] {
        let expected = if confirmation {
            c.set(json!({"confirmation_required":true,"path":confirm}));
            json!({"confirmation_required":true,"url":format!("{}{confirm}",c.server)})
        } else {
            c.set(json!({"ok":true}));
            json!({"ok":true})
        };
        let api = tool.replace('_', "");
        assert_eq!(rpc.tool(tool, args.clone()).await, expected, "{tool}");
        c.check(&api, args.clone());
        assert_eq!(c.ok(&cli).await, expected);
        c.check(&api, args);
    }
    c.set(json!({"ok":true}));
    assert_eq!(rpc.tool("logout", json!({})).await, json!({"ok":true}));
    assert_eq!(
        rpc.tool("status", json!({})).await,
        json!({"state":"signed_out"})
    );
}
