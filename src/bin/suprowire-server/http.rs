mod write_timeout;

use crate::{
    accounts,
    protocol::{Address, Arguments, operation},
    storage::Store,
};
use axum::{
    Json, Router,
    body::{Bytes, to_bytes},
    extract::{
        Path, Request, State, WebSocketUpgrade,
        ws::rejection::WebSocketUpgradeRejection,
        ws::{CloseFrame, Message, WebSocket},
    },
    http::{HeaderMap, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, RwLock},
    time::Duration,
};
use suprowire::{Error, Result, attachment, sha256, token};
use tokio::{
    sync::{Semaphore, mpsc},
    task::spawn_blocking,
    time::{Instant, interval, timeout},
};

const MAX_REQUEST: usize = 256 * 1024;
const MAX_UPLOAD: usize = 7 * 1024 * 1024;

const ACTIVITY_TTL: Duration = Duration::from_secs(45);

// One charge per report (including clears), before any subscriber lookup.
// Allow up to six buffered reports, recovering one slot per five seconds.
// Ordinary receivers send at most once per ten seconds.
fn charge_activity(busy_until: &mut Instant, now: Instant) -> bool {
    let next = now.max(*busy_until) + Duration::from_secs(5);
    if next > now + Duration::from_secs(30) {
        return false;
    }
    *busy_until = next;
    true
}

struct Activity {
    state: &'static str,
    contacts: bool,
    expires: Instant,
}

impl Activity {
    fn parse(bytes: &[u8]) -> Option<Self> {
        // Arguments rejects duplicate keys, including escaped duplicates.
        let Arguments(frame) = serde_json::from_slice(bytes).ok()?;
        if frame.as_object()?.len() != 3 || frame["type"] != "activity" {
            return None;
        }
        let state = [
            "working", "idle", "sleeping", "waiting", "problem", "unknown",
        ]
        .into_iter()
        .find(|s| frame["state"] == *s)?;
        let contacts = match frame["audience"].as_str()? {
            "owner" => false,
            "contacts" => true,
            _ => return None,
        };
        Some(Self {
            state,
            contacts,
            expires: Instant::now() + ACTIVITY_TTL,
        })
    }

    fn annotate(&self, row: &mut Value, owner: bool, now: Instant) {
        if (owner || self.contacts) && self.expires > now {
            row["activity"] = json!(self.state);
            row["activity_ttl"] = json!((self.expires - now).as_secs().max(1));
        }
    }
}

struct Listener {
    key: String,
    ready: bool,
    wake: mpsc::Sender<()>,
    activity: Option<Activity>,
}
struct Service {
    store: Arc<Store>,
    listeners: Mutex<HashMap<Address, Listener>>,
    // Keep a directory snapshot and its listener overlay on the same side
    // of credential / address changes. Never hold the listener map across SQL.
    directory: RwLock<()>,
    slots: Arc<Semaphore>,
    readers: Semaphore,
    reserved_readers: Semaphore,
    transfers: Arc<Mutex<HashSet<Address>>>,
}

impl Service {
    fn new(store: Store) -> Self {
        Self {
            store: Arc::new(store),
            listeners: Mutex::default(),
            directory: RwLock::default(),
            slots: Arc::new(Semaphore::new(32)),
            readers: Semaphore::new(32),
            reserved_readers: Semaphore::new(8),
            transfers: Arc::default(),
        }
    }

    // Bound buffering separately from operations. At capacity, leave room
    // for clients whose existing credentials can be checked without a body.
    async fn read_json(&self, key: &str, req: Request) -> Result<Bytes> {
        let _reader = match self.readers.try_acquire() {
            Ok(slot) => slot,
            Err(_) => {
                let store = self.store.clone();
                let key = key.to_owned();
                let slot = self.reserved_readers.try_acquire().map_err(|_| busy())?;
                // One-use enrollment proofs cannot call "me". If verification
                // is unavailable, report capacity rather than rejecting a
                // potentially valid proof for a different operation.
                spawn_blocking(move || store.call(&key, "me", json!({})))
                    .await?
                    .map_err(|_| busy())?;
                slot
            }
        };
        read_body(req, "application/json", MAX_REQUEST).await
    }

    async fn transfer(&self, key: &str) -> Result<Transfer> {
        let address = {
            let _slot = self.slots.try_acquire().map_err(|_| busy())?;
            self.subscriber(key).await?
        };
        let mut active = self.transfers.lock().unwrap();
        if active.len() >= 2 || !active.insert(address.clone()) {
            return Err(busy());
        }
        Ok(Transfer {
            active: self.transfers.clone(),
            address,
        })
    }

    // HTTP and RPC must report the same presence. Only look up addresses the
    // authenticated directory returned, without exposing receiver metadata to contacts.
    fn call(&self, key: &str, action: &str, args: Value) -> Result<Value> {
        let _read = matches!(action, "identity" | "agents").then(|| self.directory.read().unwrap());
        let _change = matches!(
            action,
            "rotate"
                | "revoke"
                | "redeem_device"
                | "delete_agent"
                | "rename_agent"
                | "rename_namespace"
                | "disable_member"
                | "delete_namespace"
        )
        .then(|| self.directory.write().unwrap());
        let new_key = args["token"].as_str().map(sha256);
        let result = self.store.call(key, action, args)?;
        let field = match action {
            "agents" => "agents",
            "identity" => "contacts",
            _ => {
                // Once committed, send the hint even if the caller has gone away.
                notify(self, &result, action, new_key);
                return Ok(result.data);
            }
        };
        let mut data = result.data;
        let ns = data["namespace"]
            .as_str()
            .ok_or_else(|| Error::invalid("namespace"))?
            .to_owned();
        let listeners = self.listeners.lock().unwrap();
        let now = Instant::now();
        if let Some(rows) = data[field].as_array_mut() {
            for row in rows {
                if action == "agents" && row["state"] != "offline" {
                    continue;
                }
                let Some(address) = row["agent"].as_str() else {
                    continue;
                };
                let connected = listeners
                    .get(&(ns.clone(), address.to_owned()))
                    .filter(|l| l.ready && !l.wake.is_closed());
                row["state"] = if connected.is_some() {
                    json!("online")
                } else {
                    json!("offline")
                };
                if let Some(activity) = connected.and_then(|l| l.activity.as_ref()) {
                    // agents is owner-scoped by authenticated SQL. identity
                    // always uses contact rules, even for similar addresses.
                    activity.annotate(row, action == "agents", now);
                }
            }
        }
        Ok(data)
    }

    async fn subscriber(&self, key: &str) -> Result<Address> {
        let store = self.store.clone();
        let key = key.to_owned();
        spawn_blocking(move || store.subscriber(&key)).await?
    }
}

fn failure(error: Error) -> Response {
    (
        StatusCode::from_u16(error.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        Json(json!({"error":{"code":error.code,"message":error.message}})),
    )
        .into_response()
}

async fn boundary(req: Request, next: Next) -> Response {
    let mut res = if req.headers().contains_key(header::ORIGIN) || req.uri().query().is_some() {
        failure(Error::new(
            403,
            "forbidden",
            "Origins and query parameters are unsupported.",
        ))
    } else if req.uri().path().starts_with("/v1/")
        && !suprowire::supported_client(
            req.headers()
                .get(suprowire::VERSION_HEADER)
                .and_then(|v| v.to_str().ok()),
        )
    {
        // Older clients still reach /health and update themselves.
        failure(suprowire::upgrade_required())
    } else {
        next.run(req).await
    };
    res.headers_mut()
        .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    res.headers_mut()
        .insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
    res
}

fn bearer(headers: &HeaderMap) -> Result<String> {
    let mut values = headers.get_all(header::AUTHORIZATION).iter();
    let raw = values
        .next()
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .filter(|s| token(s))
        .ok_or_else(accounts::unauthorized)?;
    if values.next().is_some() {
        return Err(accounts::unauthorized());
    }
    Ok(sha256(raw))
}

fn busy() -> Error {
    Error::new(503, "busy", "Too many concurrent operations.")
}

async fn read_body(req: Request, expected: &str, limit: usize) -> Result<Bytes> {
    let mut types = req.headers().get_all(header::CONTENT_TYPE).iter();
    let content_type = types
        .next()
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .unwrap_or_default()
        .trim();
    if !content_type.eq_ignore_ascii_case(expected)
        || types.next().is_some()
        || req.headers().contains_key(header::CONTENT_ENCODING)
    {
        return Err(Error::new(
            415,
            "unsupported_type",
            format!("Send uncompressed {expected}."),
        ));
    }
    let too_large = || Error::new(413, "too_large", "Request exceeds the size limit.");
    let seconds = if expected == attachment::BINARY {
        120
    } else {
        30
    };
    timeout(
        Duration::from_secs(seconds),
        to_bytes(req.into_body(), limit),
    )
    .await
    .map_err(|_| Error::new(408, "timeout", "Request timed out."))?
    .map_err(|_| too_large())
}

// Limit each authenticated address to one of the two transfer slots.
struct Transfer {
    active: Arc<Mutex<HashSet<Address>>>,
    address: Address,
}

impl Drop for Transfer {
    fn drop(&mut self) {
        self.active.lock().unwrap().remove(&self.address);
    }
}

// A slow reader occupies a transfer slot until Hyper drops the last body bytes.
struct Download {
    bytes: Vec<u8>,
    _permit: Transfer,
}
impl AsRef<[u8]> for Download {
    fn as_ref(&self) -> &[u8] {
        &self.bytes
    }
}

async fn transfer(state: &Service, key: String, upload: bool, req: Request) -> Result<Response> {
    let permit = state.transfer(&key).await?;
    let store = state.store.clone();
    if upload {
        let mut headers = req.headers().get_all(attachment::HEADER).iter();
        let value = headers
            .next()
            .and_then(|h| h.to_str().ok())
            .filter(|_| headers.next().is_none())
            .ok_or_else(|| Error::invalid("attachment metadata"))?;
        let meta: attachment::Upload = attachment::decode(value)?;
        meta.validate()?;
        let bytes = read_body(req, attachment::BINARY, attachment::MAX_BYTES).await?;
        let data = spawn_blocking(move || {
            let _slot = permit;
            store.upload_file(&key, &meta, &bytes)
        })
        .await??;
        Ok(Json(data).into_response())
    } else {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Get {
            attachment_id: String,
        }
        let bytes = read_body(req, "application/json", MAX_REQUEST).await?;
        let args: Get = serde_json::from_slice(&bytes).map_err(|_| Error::invalid("request"))?;
        let (info, body) = spawn_blocking(move || {
            let (info, bytes) = store.get_file(&key, &args.attachment_id)?;
            Ok::<_, Error>((
                info,
                Bytes::from_owner(Download {
                    bytes,
                    _permit: permit,
                }),
            ))
        })
        .await??;
        Ok((
            [
                (header::CONTENT_TYPE.as_str(), attachment::BINARY.to_owned()),
                (
                    header::CONTENT_DISPOSITION.as_str(),
                    "attachment".to_owned(),
                ),
                (attachment::HEADER, attachment::encode(&info)?),
            ],
            body,
        )
            .into_response())
    }
}

async fn action(state: &Arc<Service>, route: String, req: Request) -> Result<Response> {
    let action = operation(&route);
    let key = bearer(req.headers())?;
    match route.as_str() {
        "suprowire_upload_file" => return transfer(state, key, true, req).await,
        "suprowire_get_file" => return transfer(state, key, false, req).await,
        _ => {}
    }
    let (bytes, transfer) = if matches!(action, "upload_image" | "get_image") {
        let permit = state.transfer(&key).await?;
        let limit = if action == "upload_image" {
            MAX_UPLOAD
        } else {
            MAX_REQUEST
        };
        (
            read_body(req, "application/json", limit).await?,
            Some(permit),
        )
    } else {
        (state.read_json(&key, req).await?, None)
    };
    let slot = state
        .slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| busy())?;
    let service = state.clone();
    let op = action.to_owned();
    let (data, transfer) = spawn_blocking(move || {
        let _slot = slot;
        let Arguments(args) = serde_json::from_slice(&bytes).map_err(|_| {
            Error::new(
                400,
                "invalid_json",
                "Expected a JSON object with unique keys.",
            )
        })?;
        Ok::<_, Error>((service.call(&key, &op, args)?, transfer))
    })
    .await??;
    if let Some(permit) = transfer {
        let bytes =
            serde_json::to_vec(&data).map_err(|_| Error::local("json", "Invalid response."))?;
        let body = Bytes::from_owner(Download {
            bytes,
            _permit: permit,
        });
        return Ok(([(header::CONTENT_TYPE, "application/json")], body).into_response());
    }
    Ok(Json(data).into_response())
}

fn notify(
    state: &Service,
    result: &crate::protocol::Outcome,
    action: &str,
    new_key: Option<String>,
) {
    let mut listeners = state.listeners.lock().unwrap();
    if let Some(target) = &result.recipient
        && let Some(l) = listeners.get(target)
    {
        let _ = l.wake.try_send(());
    }
    if result.data["changed"] == true {
        match action {
            "rename_namespace" => listeners.retain(|(ns, _), _| result.data["previous"] != *ns),
            "delete_namespace" => listeners.retain(|(ns, _), _| result.data["namespace"] != *ns),
            "disable_member" => listeners.retain(|(ns, address), _| {
                result.data["namespace"] != *ns
                    || address.split('/').next() != result.data["owner"].as_str()
            }),
            "rename_agent" => listeners.retain(|(ns, address), _| {
                result.data["namespace"] != *ns || result.data["previous"] != *address
            }),
            _ => {}
        }
    }
    let deleted = action == "delete_agent" && result.data["changed"] == true;
    if deleted || matches!(action, "rotate" | "revoke" | "redeem_device") {
        let target = (
            result.data["namespace"].as_str().unwrap().into(),
            result.data["agent"].as_str().unwrap().into(),
        );
        let Some(listener) = listeners.get(&target) else {
            return;
        };
        if deleted || Some(&listener.key) != new_key.as_ref() {
            listeners.remove(&target);
        }
    }
}

// The event listener is exclusive per address. RPC sockets can be shared by
// multiple CLI and MCP processes without stealing that listener.
async fn rpc(
    State(state): State<Arc<Service>>,
    headers: HeaderMap,
    upgrade: std::result::Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    let key = match bearer(&headers) {
        Ok(k) => k,
        Err(e) => return failure(e),
    };
    if let Err(e) = state.subscriber(&key).await {
        return failure(e);
    }
    let Ok(ws) = upgrade else {
        return failure(Error::new(
            426,
            "upgrade_required",
            "WebSocket upgrade required.",
        ));
    };
    ws.max_message_size(MAX_REQUEST)
        .max_frame_size(MAX_REQUEST)
        .on_upgrade(move |mut ws| async move {
            while let Ok(Some(Ok(frame))) = timeout(Duration::from_secs(90), ws.recv()).await {
                let text = match frame {
                    Message::Text(s) => s,
                    Message::Ping(_) | Message::Pong(_) => continue,
                    _ => break,
                };
                let result = async {
                    let _permit = state.slots.try_acquire().map_err(|_| busy())?;
                    let (action, args) = crate::protocol::decode_rpc(text.as_bytes())?;
                    let service = state.clone();
                    let digest = key.clone();
                    spawn_blocking(move || service.call(&digest, &action, args)).await?
                }
                .await;
                let response = match result {
                    Ok(data) => json!({"data":data}),
                    Err(e) => {
                        json!({"status":e.status,"error":{"code":e.code,"message":e.message}})
                    }
                };
                if !write(&mut ws, Message::Text(response.to_string().into())).await {
                    return;
                }
            }
            close(&mut ws, 1000).await;
        })
}

// Reserve the address before the upgrade. Dropping this guard also cleans up a failed handshake.
struct Reservation {
    state: Arc<Service>,
    address: Address,
    key: String,
    rx: mpsc::Receiver<()>,
    channel: mpsc::WeakSender<()>,
}
impl Drop for Reservation {
    fn drop(&mut self) {
        let mut map = self.state.listeners.lock().unwrap();
        if map.get(&self.address).is_some_and(|l| self.owns(l)) {
            map.remove(&self.address);
        }
    }
}

async fn write(ws: &mut WebSocket, msg: Message) -> bool {
    matches!(
        timeout(Duration::from_secs(2), ws.send(msg)).await,
        Ok(Ok(()))
    )
}

impl Reservation {
    // Even a reconnect using the same key gets a distinct channel.
    fn owns(&self, listener: &Listener) -> bool {
        listener.key == self.key
            && self
                .channel
                .upgrade()
                .is_some_and(|s| listener.wake.same_channel(&s))
    }

    fn update(&self, sample: Option<Activity>) -> bool {
        let mut map = self.state.listeners.lock().unwrap();
        let Some(listener) = map
            .get_mut(&self.address)
            .filter(|l| l.ready && self.owns(l))
        else {
            return false;
        };
        listener.activity = sample;
        true
    }

    async fn valid(&self) -> bool {
        self.state
            .subscriber(&self.key)
            .await
            .is_ok_and(|a| a == self.address)
    }
    async fn run(
        mut self,
        mut ws: WebSocket,
        client: String,
        pairing: Option<String>,
        computer: Option<String>,
        activity: bool,
    ) {
        if !self.valid().await {
            close(&mut ws, 1008).await;
            return;
        }
        let store = self.state.store.clone();
        let key = self.key.clone();
        if !matches!(
            spawn_blocking(move || store.observe(
                &key,
                &client,
                pairing.as_deref(),
                computer.as_deref()
            ))
            .await,
            Ok(Ok(()))
        ) {
            close(&mut ws, 1011).await;
            return;
        }
        {
            let mut listeners = self.state.listeners.lock().unwrap();
            let Some(listener) = listeners.get_mut(&self.address).filter(|l| self.owns(l)) else {
                return;
            };
            listener.ready = true;
        }
        let ready = if activity {
            r#"{"type":"ready","activity":1,"activity_sleeping":1}"#
        } else {
            r#"{"type":"ready"}"#
        };
        if !write(&mut ws, Message::Text(ready.into())).await {
            return;
        }
        let mut heartbeat = interval(Duration::from_secs(30));
        heartbeat.tick().await;
        let mut awaiting_pong = false;
        let mut expiry = std::pin::pin!(tokio::time::sleep(ACTIVITY_TTL));
        let mut reported = false;
        let mut activity_busy_until = Instant::now();
        let code = loop {
            tokio::select! {
                hint = self.rx.recv() => {
                    if hint.is_none() || !self.valid().await {
                        break 1008;
                    }
                    if !write(&mut ws, Message::Text(r#"{"type":"inbox"}"#.into())).await {
                        return;
                    }
                }
                _ = heartbeat.tick() => {
                    if awaiting_pong || !self.valid().await {
                        break 1008;
                    }
                    if !write(&mut ws, Message::Ping(Default::default())).await {
                        return;
                    }
                    awaiting_pong = true;
                }
                _ = &mut expiry, if reported => {
                    if !self.update(None) { break 1008; }
                    reported = false;
                }
                frame = ws.recv() => match frame {
                    Some(Ok(Message::Text(text))) if activity => {
                        if !charge_activity(&mut activity_busy_until, Instant::now()) { break 1008; }
                        let Some(sample) = Activity::parse(text.as_bytes()) else { break 1008; };
                        if !self.valid().await { break 1008; }
                        reported = sample.state != "unknown";
                        expiry.as_mut().reset(sample.expires);
                        if !self.update(reported.then_some(sample)) { break 1008; }
                    }
                    Some(Ok(Message::Pong(_))) => awaiting_pong = false,
                    Some(Ok(Message::Ping(_))) => {},
                    Some(Ok(Message::Text(_) | Message::Binary(_))) => break 1008,
                    _ => break 1000,
                }
            }
        };
        drop(self);
        close(&mut ws, code).await;
    }
}

async fn close(ws: &mut WebSocket, code: u16) {
    write(
        ws,
        Message::Close(Some(CloseFrame {
            code,
            reason: Default::default(),
        })),
    )
    .await;
}

async fn events(
    State(state): State<Arc<Service>>,
    headers: HeaderMap,
    upgrade: std::result::Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    let key = match bearer(&headers) {
        Ok(k) => k,
        Err(e) => return failure(e),
    };
    let address = match state.subscriber(&key).await {
        Ok(a) => a,
        Err(e) => return failure(e),
    };
    let Ok(ws) = upgrade else {
        return failure(Error::new(
            426,
            "upgrade_required",
            "WebSocket upgrade required.",
        ));
    };
    let (wake, rx) = mpsc::channel(1);
    let channel = wake.downgrade();
    {
        let mut map = state.listeners.lock().unwrap();
        if map.contains_key(&address) {
            return failure(Error::new(
                409,
                "already_connected",
                "An active receiver owns this address.",
            ));
        }
        map.insert(
            address.clone(),
            Listener {
                ready: false,
                key: key.clone(),
                wake,
                activity: None,
            },
        );
    }
    let client = headers
        .get("suprowire-client")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("unknown")
        .to_owned();
    let pairing = headers
        .get("suprowire-pairing")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let computer = headers
        .get(suprowire::computer::HEADER)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let reserved = Reservation {
        state,
        address,
        key,
        rx,
        channel,
    };
    let mut support = headers.get_all("suprowire-activity").iter();
    let activity = support.next().is_some_and(|v| v == "1") && support.next().is_none();
    ws.max_message_size(1024)
        .max_frame_size(1024)
        .on_upgrade(move |socket| reserved.run(socket, client, pairing, computer, activity))
}

async fn post_action(
    State(state): State<Arc<Service>>,
    Path(route): Path<String>,
    request: Request,
) -> Response {
    match action(&state, route, request).await {
        Ok(result) => result,
        Err(error) => failure(error),
    }
}

fn router(state: Arc<Service>) -> Router {
    Router::new()
        .route(
            "/pair",
            get(|| async { axum::response::Html(suprowire::PAIR_PAGE) }),
        )
        .route(
            "/health",
            get(|| async { Json(json!({"service": "suprowire", "status": "ok", "api": 1, "version":suprowire::VERSION})) }),
        )
        .route("/v1/events", get(events))
        .route("/v1/rpc", get(rpc))
        .route("/v1/{action}", post(post_action))
        .fallback(|| async { failure(Error::new(404, "http_error", "Not Found")) })
        .method_not_allowed_fallback(|| async {
            failure(Error::new(405, "http_error", "Method Not Allowed"))
        })
        .layer(middleware::from_fn(boundary))
        .with_state(state)
}

async fn shutdown(state: Arc<Service>) {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate()).expect("install SIGTERM handler");
        tokio::select! {
            _ = term.recv() => {},
            _ = tokio::signal::ctrl_c() => {},
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
    state.listeners.lock().unwrap().clear();
}

pub async fn serve(store: Store, host: String, port: u16) -> Result<()> {
    let state = Arc::new(Service::new(store));
    let listener = tokio::net::TcpListener::bind((host.as_str(), port)).await?;
    eprintln!("SuproWire listening on {}", listener.local_addr()?);
    axum::serve(write_timeout::TimedWrites(listener), router(state.clone()))
        .with_graceful_shutdown(shutdown(state))
        .await?;
    Ok(())
}

#[cfg(test)]
#[path = "http/activity_tests.rs"]
mod activity_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;

    #[tokio::test]
    async fn pending_reads_leave_operation_slots_and_authenticated_capacity_available() {
        let (_dir, store, code, _) = crate::tests::http_fixture();
        let state = Arc::new(Service::new(store));
        let request = |body| {
            Request::post("/v1/me")
                .header(header::AUTHORIZATION, format!("Bearer {code}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(body)
                .unwrap()
        };
        let pending = Body::from_stream(futures_util::stream::pending::<std::io::Result<Bytes>>());
        let readers = state.readers.try_acquire_many(31).unwrap();
        let stalled = action(&state, "me".into(), request(pending));
        tokio::pin!(stalled);
        assert!(futures_util::poll!(&mut stalled).is_pending());
        assert_eq!(state.readers.available_permits(), 0);
        assert_eq!(state.slots.available_permits(), 32);
        let proof = suprowire::new_token().unwrap();
        let err = state
            .read_json(&sha256(proof), request(Body::from("{}")))
            .await
            .unwrap_err();
        assert_eq!((err.status, err.code.as_str()), (503, "busy"));
        assert_eq!(
            action(&state, "me".into(), request(Body::from("{}")))
                .await
                .unwrap()
                .status(),
            200
        );
        drop(readers);
    }

    #[tokio::test]
    async fn committed_send_wakes_the_listener_after_the_request_is_dropped() {
        let (dir, store, code, _) = crate::tests::http_fixture();
        let state = Arc::new(Service::new(store));
        let (wake, mut inbox) = mpsc::channel(1);
        state.listeners.lock().unwrap().insert(
            ("team".into(), "alice/team/review".into()),
            Listener {
                key: String::new(),
                ready: true,
                wake,
                activity: None,
            },
        );
        let writer = rusqlite::Connection::open(dir.path().join("live.sqlite")).unwrap();
        writer.execute_batch("BEGIN IMMEDIATE").unwrap();
        let req = Request::post("/v1/suprowire_send")
            .header(header::AUTHORIZATION, format!("Bearer {code}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"to":"review","body":"hello","idempotency_key":"cancelled-request"})
                    .to_string(),
            ))
            .unwrap();
        {
            let handler = action(&state, "suprowire_send".into(), req);
            tokio::pin!(handler);
            assert!(futures_util::poll!(&mut handler).is_pending());
            assert_eq!(state.slots.available_permits(), 31);
        }
        writer.execute_batch("COMMIT").unwrap();
        assert_eq!(
            timeout(Duration::from_secs(5), inbox.recv()).await.unwrap(),
            Some(())
        );
        assert_eq!(
            writer
                .query_row("SELECT count(*) FROM messages", [], |row| row
                    .get::<_, i64>(0))
                .unwrap(),
            1
        );
    }

    #[tokio::test]
    async fn a_transfer_permit_is_exclusive_to_one_address_and_released_on_drop() {
        let (_dir, store, code, review) = crate::tests::http_fixture();
        let state = Service::new(store);
        let first = state.transfer(&sha256(&code)).await.unwrap();
        assert_eq!(
            state.transfer(&sha256(&code)).await.err().unwrap().code,
            "busy"
        );
        let _second = state.transfer(&sha256(review)).await.unwrap();
        drop(first);
        assert!(state.transfer(&sha256(code)).await.is_ok());
    }
}
