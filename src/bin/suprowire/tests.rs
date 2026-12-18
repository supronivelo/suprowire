use crate::{
    attachments,
    client::{Client, origin},
    profile,
};
use axum::{Json, Router, http::StatusCode, response::Redirect, routing::post};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    sync::{Arc, Mutex},
};
use suprowire::{files, new_token, sha256};
use tempfile::tempdir;
use tokio::net::TcpListener;

pub(super) async fn server(app: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    url
}

#[test]
fn origin_rejects_ambiguous_authorities_and_remote_plaintext() {
    for s in [
        "http://example.org",
        "http://127.0.0.1.evil.invalid",
        "http://localhost@evil.invalid",
        "http://localhost%40evil.invalid",
        "http://localhost:0",
        "http://[::1]:65536",
        "http://[::1]example.org",
        "https://example.org?secret",
        "https://example.org#fragment",
        "https://user:password@example.org",
        "https://example.org/path",
        "https://example.org/t/test",
        "https://example.org/t/ca9830fa904546429e822647bfad37a1/..",
        "https://example.org/t/ca9830fa904546429e822647bfad37a1?x",
        "http://example.org/t/ca9830fa904546429e822647bfad37a1",
        "https://example.org\n",
        "ws://localhost",
        "https://host//",
        "https://127.0.0.1:",
        "https://.bad",
        "http://127.1",
        "http://[::ffff:7f00:1]",
        "http://localhost:8@other",
    ] {
        assert!(origin(s).is_err(), "{s}");
    }
    assert_eq!(
        origin("https://My.Server.org/").unwrap(),
        "https://my.server.org"
    );
    for host in ["localhost", "127.0.0.1", "[::1]"] {
        let base = format!("http://{host}:8080");
        assert_eq!(origin(&format!("{base}/")).unwrap(), base);
        let team = format!("{base}/t/ca9830fa904546429e822647bfad37a1");
        assert_eq!(origin(&team).unwrap(), team);
    }
}

#[cfg(unix)]
#[test]
fn unsafe_profiles_and_links_are_rejected() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let root = tempdir().unwrap();
    let path = root.path().join("key");
    fs::write(
        &path,
        json!({"url":"http://localhost","token":new_token().unwrap()}).to_string(),
    )
    .unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(profile::load(&path).is_err());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o400)).unwrap();
    assert!(profile::load(&path).is_ok());
    let link = root.path().join("link");
    symlink(&path, &link).unwrap();
    assert!(profile::load(&link).is_err());
}

#[tokio::test]
async fn uncertain_provision_reuses_key_and_publishes_only_confirmed_fields() {
    let root = tempdir().unwrap();
    let profile = root.path().join("agent");
    let pending = root.path().join("agent.pending");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let app = Router::new().route(
        "/v1/register",
        post(move |Json(args): Json<Value>| {
            let log = log.clone();
            async move {
                let mut keys = log.lock().unwrap();
                keys.push(args["token"].clone());
                let agent = if keys.len() == 1 {
                    "alice/dev/other"
                } else {
                    "alice/dev/code"
                };
                Json(
                    json!({"agent":agent,"namespace":"dev","visibility":"private",
                "creation_type":args["creation_type"],"untrusted_echo":args["token"]}),
                )
            }
        }),
    );
    let c = Client::new(&server(app).await, new_token().unwrap()).unwrap();
    let args = json!({"name":"code","visibility":"private","creation_type":"manual"});
    let err = profile::provision(&c, &profile, "register", args.clone())
        .await
        .unwrap_err();
    assert!(err.message.contains("Repeat"), "{}", err.code);
    assert!(!profile.exists());
    assert!(profile::load(&pending).is_err());
    let record: Value = serde_json::from_slice(&fs::read(&pending).unwrap()).unwrap();
    assert_eq!(record["token"], seen.lock().unwrap()[0]);
    assert!(
        profile::provision(
            &c,
            &profile,
            "register",
            json!({"name":"other","creation_type":"manual"})
        )
        .await
        .is_err()
    );
    let ok = profile::provision(&c, &profile, "register", args.clone())
        .await
        .unwrap();
    assert!(ok.get("untrusted_echo").is_none());
    assert_eq!(ok["creation_type"], "manual");
    assert!(
        profile::provision(&c, &profile, "register", args)
            .await
            .is_err()
    );
    assert!(!pending.exists());
    assert_eq!(profile::load(&profile).unwrap().token, record["token"]);
    let log = seen.lock().unwrap();
    assert_eq!(log.len(), 2);
    assert_eq!(log[0], log[1]);
}

#[test]
fn creation_type_uses_only_registration_metadata() {
    for kind in ["manual", "generated"] {
        let info = json!({"creation_type":kind,"agent":"alice/team/codex-0123456789"});
        assert_eq!(profile::creation_type(&info), Some(kind));
    }
    for info in [
        json!({"agent":"alice/team/codex-0123456789"}),
        json!({"creation_type":"automatic"}),
        json!({"creation_type":"renamed"}),
        json!({"creation_type":false}),
    ] {
        assert_eq!(profile::creation_type(&info), None);
    }
}

#[tokio::test]
async fn definitive_failure_discards_only_new_pending_key_and_redacts_response() {
    let app = Router::new().route(
        "/v1/enroll",
        post(|headers: axum::http::HeaderMap| async move {
            (
                StatusCode::FORBIDDEN,
                Json(json!({"error":{"code":"invalid_invitation","message":headers["authorization"].to_str().unwrap()}})),
            )
        }),
    );
    let raw = new_token().unwrap();
    let client = Client::new(&server(app).await, raw.clone()).unwrap();
    let root = tempdir().unwrap();
    let error = profile::provision(
        &client,
        &root.path().join("profile"),
        "enroll",
        json!({"namespace":"team","owner":"bob"}),
    )
    .await
    .unwrap_err();
    assert_eq!(error.status, 403);
    assert!(!error.message.contains(&raw));
    assert_eq!(root.path().read_dir().unwrap().count(), 0);
}

#[tokio::test]
async fn never_follow_http_or_event_redirects() {
    let app = Router::new().fallback(|| async { Redirect::temporary("/elsewhere") });
    let c = Client::new(&server(app).await, new_token().unwrap()).unwrap();
    assert_eq!(c.call("me", json!({})).await.unwrap_err().code, "redirect");
    assert_eq!(c.events("codex", None).await.unwrap_err().code, "redirect");
}

#[cfg(unix)]
#[test]
fn descriptor_upload_rejects_symlink_hardlink_escape_and_tampering() {
    use std::os::unix::fs::symlink;
    let tmp = tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap().join("approved");
    files::mkdir(&root).unwrap();
    let path = root.join("test.png");
    image::DynamicImage::new_rgb8(2, 2).save(&path).unwrap();
    let outside = tmp.path().join("outside.png");
    fs::copy(&path, &outside).unwrap();
    fs::hard_link(&outside, root.join("hard.png")).unwrap();
    symlink(&path, root.join("alias.png")).unwrap();
    symlink(&root, root.join("dir")).unwrap();
    fs::write(root.join("private.png"), b"private text").unwrap();
    let upload = |base: &Path, s: &str| {
        attachments::upload(base, json!({"path":s,"idempotency_key":"test-key"}))
    };
    for name in [
        "dir/test.png",
        "alias.png",
        "hard.png",
        "../outside.png",
        "private.png",
        path.to_str().unwrap(),
    ] {
        assert!(upload(&root, name).is_err(), "{name}");
    }
    assert!(upload(&root.join("dir"), "test.png").is_err());
    let (payload, hash) = upload(&root, "test.png").unwrap();
    let raw = fs::read(&path).unwrap();
    assert_eq!(hash, sha256(&raw));
    let mut result = json!({"attachment":{"id":"a","mime_type":"image/png","size_bytes":raw.len(),"sha256":hash},"data_base64":payload["data_base64"]});
    let mut broken = result.clone();
    broken["attachment"]["mime_type"] = json!("image/webp");
    assert!(attachments::verified(&mut broken, "a").is_err());
    let mut broken = result.clone();
    broken["attachment"]["sha256"] = json!("bad");
    assert!(attachments::verified(&mut broken, "a").is_err());
    let block = attachments::verified(&mut result, "a").unwrap();
    assert_eq!(block["data"], payload["data_base64"]);
    assert!(result.get("data_base64").is_none());
}

#[tokio::test]
async fn never_publish_corrupt_or_misdirected_downloads() {
    use suprowire::attachment::{self, BINARY, HEADER};
    use uuid::Uuid;
    let root = tempdir().unwrap();
    let output = root.path().join("download");
    let id = Uuid::new_v4().to_string();
    let info = json!({"id":id,"filename":"report.zip","size_bytes":3,"sha256":sha256(b"abc"),"mime_type":BINARY});
    for (field, value) in [
        ("id", json!(Uuid::new_v4().to_string())),
        ("size_bytes", json!(4)),
        ("size_bytes", json!(2)),
        ("size_bytes", json!(attachment::MAX_BYTES + 1)),
        ("sha256", json!(sha256(b"xyz"))),
    ] {
        let mut meta = info.clone();
        meta[field] = value;
        let header = attachment::encode(&meta).unwrap();
        let app = Router::new().route(
            "/v1/suprowire_get_file",
            post(move || async move {
                (
                    [(HEADER, header), ("content-type", BINARY.to_string())],
                    b"abc".to_vec(),
                )
            }),
        );
        let c = Client::new(&server(app).await, new_token().unwrap()).unwrap();
        // Exercise the HTTP checks independently of key discovery, which
        // also fails on this mock server.
        assert!(
            c.raw_download(&id, 3, &sha256(b"abc")).await.is_err(),
            "{field}"
        );
        let dest = attachments::Destination::Path(output.clone());
        assert!(attachments::download(&c, id.clone(), dest).await.is_err());
        assert_eq!(root.path().read_dir().unwrap().count(), 0);
    }
}

#[tokio::test]
async fn cloud_limit_uses_decimal_bytes_and_the_effective_endpoint() {
    let mut client = Client::new("http://127.0.0.1:8123", new_token().unwrap()).unwrap();
    assert_eq!(client.file_limit(), 16 * 1024 * 1024);
    client.simulate_cutover("https://example.org/t/ca9830fa904546429e822647bfad37a1");
    assert_eq!(client.file_limit(), 1_000_000_000);
    let root = tempdir().unwrap();
    let path = root.path().join("too-large");
    fs::File::create(&path)
        .unwrap()
        .set_len(1_000_000_001)
        .unwrap();
    let error = attachments::upload_file(&client, None, path, "large-file".into())
        .await
        .unwrap_err();
    assert_eq!(error.code, "too_large");
    assert!(error.message.contains("1 GB"));
}

#[tokio::test]
async fn cloud_upload_and_download_keep_one_authenticated_file_across_parts() {
    use axum::{
        body::Bytes,
        extract::{DefaultBodyLimit, State},
        http::HeaderMap,
    };
    use suprowire::attachment::{self, BINARY, HEADER, MAX_BYTES, PART_BYTES};

    const SIZE: usize = MAX_BYTES + 7;
    const ID: &str = "3260be89-aabc-4e51-8ea4-adb3ec29ae49";
    const TEAM: &str = "/t/ca9830fa904546429e822647bfad37a1";
    #[derive(Default)]
    struct Transfer {
        info: Value,
        parts: Vec<Bytes>,
        bad_step: bool,
        file_limit: Option<u64>,
        change_header: bool,
    }
    type Shared = Arc<Mutex<Transfer>>;
    async fn upload(State(state): State<Shared>, headers: HeaderMap, data: Bytes) -> Json<Value> {
        let mut stored = state.lock().unwrap();
        let meta: Value = attachment::decode(headers[HEADER].to_str().unwrap()).unwrap();
        assert_eq!(meta["filename"], "sw1.bin");
        assert_eq!(meta["idempotency_key"], "large-file");
        assert_eq!(meta["size_bytes"], SIZE);
        if stored.bad_step {
            assert_eq!(meta["part"], 0);
            return Json(json!({"next_part":3}));
        }
        let replayed = stored.parts.len() == 3;
        if replayed {
            assert_eq!(meta["part"], 0);
            assert_eq!(data, stored.parts[0]);
        } else {
            let part = stored.parts.len();
            assert_eq!(meta["part"], part);
            assert_eq!(data.len(), PART_BYTES.min(SIZE - part * PART_BYTES));
            if part == 0 {
                stored.info = json!({"id":ID,"filename":"sw1.bin","mime_type":BINARY,
                    "size_bytes":SIZE,"sha256":meta["sha256"],"created_at":"2026-01-01T00:00:00Z"});
            }
            assert_eq!(stored.info["sha256"], meta["sha256"]);
            stored.parts.push(data);
            if stored.parts.len() < 3 {
                return Json(json!({"next_part":part + 1}));
            }
        }
        Json(json!({"attachment":stored.info,"replayed":replayed}))
    }
    async fn download(
        State(state): State<Shared>,
        Json(args): Json<Value>,
    ) -> impl axum::response::IntoResponse {
        let stored = state.lock().unwrap();
        assert_eq!(args["attachment_id"], ID);
        let part = args["part"].as_u64().unwrap() as usize;
        let mut info = stored.info.clone();
        if stored.change_header && part == 1 {
            info["created_at"] = json!("2026-01-02T00:00:00Z");
        }
        (
            [
                (HEADER, attachment::encode(&info).unwrap()),
                ("content-type", BINARY.to_string()),
            ],
            stored.parts[part].clone(),
        )
    }
    fn keys(state: &Shared, args: &Value) -> Value {
        let mut record =
            json!({"public_key":args["public_key"],"agent":"alice/team/code","agent_id":1});
        if let Some(limit) = state.lock().unwrap().file_limit {
            record["file_limit_bytes"] = json!(limit);
        }
        record
    }
    // Realtime actions use the RPC socket. Transfers stay on HTTP.
    async fn rpc(
        State(state): State<Shared>,
        ws: axum::extract::ws::WebSocketUpgrade,
    ) -> axum::response::Response {
        use axum::extract::ws::Message;
        ws.on_upgrade(move |mut socket| async move {
            while let Some(Ok(Message::Text(text))) = socket.recv().await {
                let request: Value = serde_json::from_str(&text).unwrap();
                assert_eq!(request["action"], "suprowire_keys");
                let reply = json!({"data": keys(&state, &request["args"])}).to_string();
                if socket.send(Message::Text(reply.into())).await.is_err() {
                    break;
                }
            }
        })
    }
    let state = Shared::default();
    let routes = Router::new()
        .route("/v1/rpc", axum::routing::get(rpc))
        .route("/v1/suprowire_upload_file", post(upload))
        .route("/v1/suprowire_get_file", post(download))
        .layer(DefaultBodyLimit::max(PART_BYTES))
        .with_state(state.clone());
    let base = server(Router::new().nest(TEAM, routes)).await;
    let client = Client::new(&format!("{base}{TEAM}"), new_token().unwrap()).unwrap();
    let meta = attachment::Upload {
        filename: "test.zip".into(),
        idempotency_key: "large-file".into(),
    };
    let send = || client.upload_file(&meta, vec![17; SIZE]);
    state.lock().unwrap().file_limit = Some(1_000_000);
    let error = client
        .upload_file(&meta, vec![7; 1_000_001])
        .await
        .unwrap_err();
    assert_eq!(error.code, "too_large");
    assert!(error.message.contains("1 MB"));
    assert!(state.lock().unwrap().parts.is_empty());
    state.lock().unwrap().file_limit = None;
    state.lock().unwrap().bad_step = true;
    assert_eq!(send().await.unwrap_err().code, "bad_response");
    state.lock().unwrap().bad_step = false;
    let result = send().await.unwrap();
    assert_eq!(result["replayed"], false);
    state.lock().unwrap().file_limit = Some(1_000_000);
    assert_eq!(send().await.unwrap()["replayed"], true);
    let (info, bytes) = client.get_file(ID).await.unwrap();
    assert_eq!(info, result["attachment"]);
    assert_eq!(info["filename"], "test.zip");
    assert_eq!(bytes.len(), SIZE);
    assert!(bytes.iter().all(|b| *b == 17));
    assert_ne!(info["sha256"], state.lock().unwrap().info["sha256"]);
    state.lock().unwrap().change_header = true;
    // Image-only requests must reject the descriptor before any large transfer.
    assert_eq!(
        client
            .call("suprowire_get_image", json!({"attachment_id":ID}))
            .await
            .unwrap_err()
            .code,
        "invalid_arguments",
    );
    assert_eq!(client.get_file(ID).await.unwrap_err().code, "bad_response");
    state.lock().unwrap().change_header = false;
    let root = tempdir().unwrap();
    let path = root.path().join("corrupt");
    for len in [6, 8, 7] {
        state.lock().unwrap().parts[2] = Bytes::from(vec![0; len]);
        let dest = attachments::Destination::Path(path.clone());
        assert_eq!(
            attachments::download(&client, ID.into(), dest)
                .await
                .unwrap_err()
                .code,
            "bad_response"
        );
        assert!(!path.exists());
    }
}

#[tokio::test]
async fn cloud_retries_only_the_failed_part_and_skips_a_confirmed_prefix() {
    use axum::{
        body::{Body, Bytes},
        extract::{DefaultBodyLimit, State},
        http::HeaderMap,
        response::IntoResponse,
    };
    use futures_util::{StreamExt, stream};
    use suprowire::attachment::{self, BINARY, HEADER, MAX_BYTES, PART_BYTES};
    const SIZE: usize = MAX_BYTES + 7;
    const ID: &str = "3260be89-aabc-4e51-8ea4-adb3ec29ae49";
    const TEAM: &str = "/t/ca9830fa904546429e822647bfad37a1";

    #[derive(Default)]
    struct Requests {
        uploads: Vec<(Value, Bytes)>,
        downloads: Vec<usize>,
    }
    type Shared = Arc<Mutex<Requests>>;
    async fn upload(
        State(state): State<Shared>,
        headers: HeaderMap,
        data: Bytes,
    ) -> impl IntoResponse {
        let mut calls = state.lock().unwrap();
        let meta: Value = attachment::decode(headers[HEADER].to_str().unwrap()).unwrap();
        calls.uploads.push((meta, data));
        match calls.uploads.len() {
            1 => (StatusCode::OK, Json(json!({"next_part":2}))),
            2 => (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({"error":{"code":"busy"}})),
            ),
            3 => (
                StatusCode::OK,
                Json(json!({"attachment":{"id":ID},"replayed":false})),
            ),
            4 => (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({"error":{"code":"busy"}})),
            ),
            _ => (
                StatusCode::CONFLICT,
                Json(json!({"error":{"code":"quota_exceeded"}})),
            ),
        }
    }
    async fn download(
        State(state): State<Shared>,
        Json(args): Json<Value>,
    ) -> axum::response::Response {
        let mut calls = state.lock().unwrap();
        let part = args["part"].as_u64().unwrap() as usize;
        calls.downloads.push(part);
        let hash = &calls.uploads[0].0["sha256"];
        let header = attachment::encode(&json!({"id":ID,"size_bytes":SIZE,"sha256":hash})).unwrap();
        let body = match calls.downloads.len() {
            2 => {
                return (
                    StatusCode::SERVICE_UNAVAILABLE,
                    Json(json!({"error":{"code":"storage_unavailable"}})),
                )
                    .into_response();
            }
            3 => {
                // Force the HTTP body to fail after some bytes are visible.
                let partial = stream::once(async {
                    Ok::<_, std::io::Error>(Bytes::from_static(b"bad prefix"))
                });
                let broken = stream::once(async {
                    tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                    Err(std::io::Error::other("connection reset"))
                });
                Body::from_stream(partial.chain(broken))
            }
            _ => Body::from(vec![17; if part == 2 { 7 } else { PART_BYTES }]),
        };
        (
            [(HEADER, header), ("content-type", BINARY.to_string())],
            body,
        )
            .into_response()
    }
    let state = Shared::default();
    let routes = Router::new()
        .route("/v1/suprowire_upload_file", post(upload))
        .route("/v1/suprowire_get_file", post(download))
        .layer(DefaultBodyLimit::max(PART_BYTES))
        .with_state(state.clone());
    let base = server(Router::new().nest(TEAM, routes)).await;
    let client = Client::new(&format!("{base}{TEAM}"), new_token().unwrap()).unwrap();
    let meta = attachment::Upload {
        filename: "sw1.bin".into(),
        idempotency_key: "retry-file".into(),
    };
    let data = vec![17; SIZE];
    let hash = sha256(&data);
    client.raw_upload(&meta, data, &hash).await.unwrap();
    {
        let calls = state.lock().unwrap();
        assert_eq!(calls.uploads.len(), 3);
        assert_eq!(calls.uploads[0].0["part"], 0);
        assert_eq!(calls.uploads[1].0["part"], 2);
        assert_eq!(calls.uploads[1], calls.uploads[2]);
    }
    let (_, bytes) = client.raw_download(ID, SIZE, &hash).await.unwrap();
    assert_eq!(bytes.len(), SIZE);
    assert_eq!(state.lock().unwrap().downloads, [0, 1, 1, 1, 2]);
    // A small encrypted file or image may also contend with a large file.
    // Retry contention, then stop as soon as the server denies the upload.
    let small = attachment::Upload {
        filename: "sw1.bin".into(),
        idempotency_key: "small-file".into(),
    };
    let err = client
        .raw_upload(&small, vec![1], &sha256([1]))
        .await
        .unwrap_err();
    assert_eq!(err.code, "quota_exceeded");
    let calls = state.lock().unwrap();
    assert_eq!(calls.uploads.len(), 5);
    assert_eq!(calls.uploads[3], calls.uploads[4]);
}
