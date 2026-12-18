//! Real API authentication, disposable SQLite and loopback event sockets.
use super::*;
use futures_util::{SinkExt, StreamExt};
use suprowire::new_token;
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{Error as WsError, Message as Frame, client::IntoClientRequest},
};

type Socket = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

struct Lab {
    _dir: tempfile::TempDir,
    state: Arc<Service>,
    server: tokio::task::JoinHandle<()>,
    url: String,
    owner: String,
    agent: String,
    other: String,
    sibling: String,
}

impl Drop for Lab {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl Lab {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("live.sqlite");
        let db = crate::storage::initialize(&path, true).unwrap();
        let invitation = accounts::invite(&db, "team", "alice", accounts::Mode::Bootstrap).unwrap();
        let state = Arc::new(Service::new(Store::new(path, db)));
        let call =
            |key: &str, action: &str, args: Value| state.call(&sha256(key), action, args).unwrap();
        let member = |name: &str, invitation: Value| {
            let token = new_token().unwrap();
            call(
                invitation["invitation"].as_str().unwrap(),
                "enroll",
                json!({"namespace":"team","owner":name,"token":token}),
            );
            token
        };
        let owner = member("alice", invitation);
        let b = member("bob", call(&owner, "invite", json!({"owner":"bob"})));
        let register = |key: &str, name: &str| {
            let token = new_token().unwrap();
            call(
                key,
                "register",
                json!({"token":token,"creation_type":"manual","visibility":"namespace","name":name}),
            );
            token
        };
        let agent = register(&owner, "code");
        let sibling = register(&owner, "review");
        let other = register(&b, "code");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v1/events", listener.local_addr().unwrap());
        let app = router(state.clone());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Self {
            _dir: dir,
            state,
            server,
            url,
            owner,
            agent,
            other,
            sibling,
        }
    }
    fn call(&self, key: &str, action: &str, args: Value) -> Value {
        self.state.call(&sha256(key), action, args).unwrap()
    }
    fn owner_row(&self) -> Value {
        self.call(&self.owner, "agents", json!({}))["agents"][0].clone()
    }
    fn contact(&self, token: &str) -> Value {
        self.call(token, "identity", json!({}))["contacts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["agent"] == "alice/team/code")
            .cloned()
            .unwrap_or(Value::Null)
    }
    async fn connect(&self, key: &str, activity: &[&str]) -> std::result::Result<Socket, WsError> {
        let mut req = self.url.as_str().into_client_request().unwrap();
        req.headers_mut().insert(
            header::AUTHORIZATION,
            format!("Bearer {key}").parse().unwrap(),
        );
        req.headers_mut().insert(
            suprowire::VERSION_HEADER,
            suprowire::VERSION.parse().unwrap(),
        );
        for v in activity {
            req.headers_mut()
                .append("suprowire-activity", v.parse().unwrap());
        }
        let (ws, _) = connect_async(req).await?;
        Ok(ws)
    }
    async fn supported(&self, key: &str) -> Socket {
        let mut ws = self.connect(key, &["1"]).await.unwrap();
        assert_eq!(
            next(&mut ws).await,
            Frame::text(r#"{"type":"ready","activity":1,"activity_sleeping":1}"#)
        );
        ws
    }
}

async fn next(ws: &mut Socket) -> Frame {
    timeout(Duration::from_secs(3), ws.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap()
}

fn packet(state: &str, audience: &str) -> Frame {
    Frame::text(json!({"type":"activity","state":state,"audience":audience}).to_string())
}

async fn publish(ws: &mut Socket, state: &str, audience: &str) {
    ws.send(packet(state, audience)).await.unwrap();
    // Event frames produce no echo or inbox notification. Use a ping as a barrier.
    ws.send(Frame::Ping(vec![7].into())).await.unwrap();
    assert_eq!(next(ws).await, Frame::Pong(vec![7].into()));
}

fn absent(row: &Value) {
    assert!(row.get("activity").is_none() && row.get("activity_ttl").is_none());
}

#[test]
fn activity_budget_refills_gradually_and_never_banks_extra_idle_time() {
    let start = Instant::now();
    let mut budget = start;
    for now in [start, start + Duration::from_secs(600)] {
        for _ in 0..6 {
            assert!(charge_activity(&mut budget, now));
        }
        assert!(!charge_activity(
            &mut budget,
            now + Duration::from_millis(4999)
        ));
        assert!(charge_activity(&mut budget, now + Duration::from_secs(5)));
        assert!(!charge_activity(&mut budget, now + Duration::from_secs(5)));
    }
}

#[tokio::test]
async fn sleeping_is_online_and_respects_the_current_audience() {
    let lab = Lab::new().await;
    let mut ws = lab.supported(&lab.agent).await;
    publish(&mut ws, "sleeping", "owner").await;
    assert_eq!(lab.owner_row()["activity"], "sleeping");
    absent(&lab.contact(&lab.other));
    publish(&mut ws, "sleeping", "contacts").await;
    let contact = lab.contact(&lab.other);
    assert_eq!(contact["state"], "online");
    assert_eq!(contact["activity"], "sleeping");
    assert!((1..=45).contains(&contact["activity_ttl"].as_u64().unwrap()));
    publish(&mut ws, "idle", "contacts").await;
    assert_eq!(lab.contact(&lab.other)["activity"], "idle");
}

#[tokio::test]
async fn activity_flood_including_clears_closes_only_that_event_socket() {
    let lab = Lab::new().await;
    let mut ws = lab.supported(&lab.agent).await;
    let mut other = lab.supported(&lab.sibling).await;
    for _ in 0..3 {
        publish(&mut ws, "working", "contacts").await;
        publish(&mut ws, "unknown", "owner").await;
    }
    ws.send(packet("idle", "owner")).await.unwrap();
    assert!(matches!(next(&mut ws).await,Frame::Close(Some(frame)) if u16::from(frame.code)==1008));
    absent(&lab.owner_row());
    publish(&mut other, "idle", "owner").await;
    let mut new_socket = lab.supported(&lab.agent).await;
    publish(&mut new_socket, "waiting", "owner").await;
    assert_eq!(lab.owner_row()["activity"], "waiting");
}

#[tokio::test]
async fn activity_requires_a_valid_exclusive_opted_in_event_socket() {
    let lab = Lab::new().await;
    for key in [&new_token().unwrap(), &lab.owner] {
        assert!(matches!(lab.connect(key,&["1"]).await, Err(WsError::Http(r)) if r.status()==401));
    }
    for header in [&[][..], &["2"], &["1", "1"]] {
        let mut ws = lab.connect(&lab.agent, header).await.unwrap();
        assert_eq!(next(&mut ws).await, Frame::text(r#"{"type":"ready"}"#));
        absent(&lab.owner_row());
        ws.send(packet("working", "contacts")).await.unwrap();
        assert!(
            matches!(next(&mut ws).await,Frame::Close(Some(frame)) if u16::from(frame.code)==1008)
        );
    }
    let mut ws = lab.supported(&lab.agent).await;
    assert!(
        matches!(lab.connect(&lab.agent,&["1"]).await, Err(WsError::Http(r)) if r.status()==409)
    );
    assert!(
        lab.state
            .call(&sha256(&lab.agent), "agents", json!({}))
            .is_err()
    );
    ws.send(Frame::text(
        r#"{"type":"activity","state":"idle","audience":"contacts","body":"never"}"#,
    ))
    .await
    .unwrap();
    assert!(matches!(next(&mut ws).await,Frame::Close(Some(frame)) if u16::from(frame.code)==1008));
}

#[tokio::test]
async fn activity_respects_directory_scope_clearing_expiry_rotation_and_reconnect() {
    let lab = Lab::new().await;
    let mut ws = lab.supported(&lab.agent).await;
    publish(&mut ws, "waiting", "owner").await;
    let row = lab.owner_row();
    assert_eq!(row["state"], "online");
    assert_eq!(row["activity"], "waiting");
    assert!((1..=45).contains(&row["activity_ttl"].as_u64().unwrap()));
    for token in [&lab.sibling, &lab.other] {
        let contact = lab.contact(token);
        assert_eq!(contact["state"], "online");
        absent(&contact);
    }
    publish(&mut ws, "working", "contacts").await;
    for token in [&lab.sibling, &lab.other] {
        assert_eq!(lab.contact(token)["activity"], "working");
    }
    lab.call(
        &lab.owner,
        "visibility",
        json!({"name":"code","visibility":"private"}),
    );
    assert!(lab.contact(&lab.other).is_null());
    assert_eq!(lab.contact(&lab.sibling)["activity"], "working");
    lab.call(
        &lab.owner,
        "visibility",
        json!({"name":"code","visibility":"namespace"}),
    );
    publish(&mut ws, "unknown", "owner").await;
    absent(&lab.owner_row());
    absent(&lab.contact(&lab.other));
    publish(&mut ws, "problem", "contacts").await;
    {
        let mut map = lab.state.listeners.lock().unwrap();
        map.values_mut()
            .next()
            .unwrap()
            .activity
            .as_mut()
            .unwrap()
            .expires = Instant::now();
    }
    absent(&lab.owner_row());
    absent(&lab.contact(&lab.other));
    publish(&mut ws, "idle", "contacts").await;
    ws.send(Frame::Close(None)).await.unwrap();
    let _ = timeout(Duration::from_secs(3), ws.next()).await.unwrap();
    let mut ws = lab.supported(&lab.agent).await;
    absent(&lab.owner_row());
    publish(&mut ws, "working", "contacts").await;
    let replacement = new_token().unwrap();
    lab.call(
        &lab.owner,
        "rotate",
        json!({"name":"code","token":replacement}),
    );
    absent(&lab.contact(&lab.other));
    assert!(matches!(next(&mut ws).await,Frame::Close(Some(frame)) if u16::from(frame.code)==1008));
    assert!(
        matches!(lab.connect(&lab.agent,&["1"]).await,Err(WsError::Http(r)) if r.status()==401)
    );
    let mut fresh = lab.supported(&replacement).await;
    absent(&lab.owner_row());
    absent(&lab.contact(&lab.other));
    publish(&mut fresh, "idle", "owner").await;
    assert_eq!(lab.owner_row()["activity"], "idle");
}

#[tokio::test]
async fn activity_expires_on_member_or_namespace_removal_without_waiting_for_a_heartbeat() {
    let lab = Lab::new().await;
    rusqlite::Connection::open(lab._dir.path().join("live.sqlite"))
        .unwrap()
        .execute("INSERT INTO server_admins VALUES('team','alice')", [])
        .unwrap();
    let mut a = lab.supported(&lab.agent).await;
    let mut b = lab.supported(&lab.other).await;
    publish(&mut a, "working", "owner").await;
    publish(&mut b, "waiting", "contacts").await;
    let me = lab.call(&lab.owner, "me", json!({}));
    lab.call(
        &lab.owner,
        "disable_member",
        json!({"namespace":"team","owner":"bob","namespace_id":me["namespace_id"]}),
    );
    assert_eq!(lab.state.listeners.lock().unwrap().len(), 1);
    assert_eq!(lab.owner_row()["activity"], "working");
    let admin = new_token().unwrap();
    let temp = lab.call(
        &lab.owner,
        "create_namespace",
        json!({"namespace":"temp","token":admin}),
    );
    let key = new_token().unwrap();
    lab.call(
        &admin,
        "register",
        json!({"token":key,"name":"code","visibility":"namespace","creation_type":"manual"}),
    );
    let mut c = lab.supported(&key).await;
    publish(&mut c, "problem", "contacts").await;
    assert_eq!(lab.owner_row()["activity"], "working");
    lab.call(
        &lab.owner,
        "delete_namespace",
        json!({"namespace":"temp","namespace_id":temp["namespace_id"]}),
    );
    assert_eq!(lab.state.listeners.lock().unwrap().len(), 1);
    assert_eq!(lab.owner_row()["activity"], "working");
    for mut old in [b, c] {
        assert!(
            matches!(next(&mut old).await, Frame::Close(Some(frame)) if u16::from(frame.code)==1008)
        );
    }
}

#[tokio::test]
async fn delayed_cleanup_cannot_write_or_remove_the_new_socket_with_the_same_key() {
    let lab = Lab::new().await;
    let (wake, rx) = mpsc::channel(1);
    let stale = Reservation {
        state: lab.state.clone(),
        address: ("team".into(), "alice/team/code".into()),
        key: sha256(&lab.agent),
        rx,
        channel: wake.downgrade(),
    };
    let mut ws = lab.supported(&lab.agent).await;
    publish(&mut ws, "working", "owner").await;
    assert!(!stale.update(None));
    drop(stale);
    assert_eq!(lab.owner_row()["activity"], "working");
}

#[test]
fn activity_rejects_noncanonical_shapes_and_uses_a_bounded_monotonic_ttl() {
    for invalid in [
        r#"["activity","idle","owner"]"#,
        r#"{"type":"activity","state":"working","state":"idle","audience":"contacts"}"#,
        r#"{"type":"activity","state":"idle","audience":"owner","audi\u0065nce":"contacts"}"#,
        r#"{"type":"activity","state":"idle","audience":"public"}"#,
        r#"{"type":"activity","state":"busy","audience":"owner"}"#,
        r#"{"type":"report","state":"waiting","audience":"owner"}"#,
        r#"{"type":"activity","state":null,"audience":"owner"}"#,
        r#"{"type":"activity","state":"idle"}"#,
    ] {
        assert!(Activity::parse(invalid.as_bytes()).is_none());
    }
    let sample =
        Activity::parse(br#"{"type":"activity","state":"idle","audience":"owner"}"#).unwrap();
    for (elapsed, ttl) in [(0, 45), (499, 44), (44999, 1), (45000, 0), (48000, 0)] {
        let mut row = json!({});
        sample.annotate(
            &mut row,
            true,
            sample.expires - ACTIVITY_TTL + Duration::from_millis(elapsed),
        );
        if ttl > 0 {
            assert_eq!(row["activity_ttl"], ttl);
        } else {
            absent(&row);
        }
    }
}
