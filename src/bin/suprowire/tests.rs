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
    for kind in ["manual", "generated", "automatic"] {
        let info =
            json!({"creation_type":kind,"replies_only":true,"agent":"alice/team/codex-0123456789"});
        assert_eq!(profile::creation_type(&info), Some(kind));
    }
    for info in [
        json!({"agent":"alice/team/codex-0123456789","replies_only":true}),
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
        assert!(c.raw_download(&id).await.is_err(), "{field}");
        let dest = attachments::Destination::Path(output.clone());
        assert!(attachments::download(&c, id.clone(), dest).await.is_err());
        assert_eq!(root.path().read_dir().unwrap().count(), 0);
    }
}
