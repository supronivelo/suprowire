//! One local identity and one pinned endpoint. Neither transport follows redirects.
use crate::{cutover, encryption};
use futures_util::{SinkExt, StreamExt};
use http_body_util::{BodyExt, Full};
use hyper::{
    Request, Response,
    body::{Bytes, Incoming},
    header,
};
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::{
    client::legacy::{Client as HttpClient, connect::HttpConnector},
    rt::TokioExecutor,
};
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use suprowire::{Error, Result, attachment, canonical_id, token};
use tokio::{net::TcpStream, time::timeout};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async_with_config,
    tungstenite::{self, client::IntoClientRequest, protocol::WebSocketConfig},
};

const MAX_RESPONSE: usize = 8 * 1024 * 1024;
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(150);
pub type Events = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub use suprowire::origin;

#[derive(Clone)]
enum Transport {
    Local(HttpClient<HttpConnector, Full<Bytes>>),
    Tls(HttpClient<HttpsConnector<HttpConnector>, Full<Bytes>>),
}

#[derive(Clone)]
pub(crate) struct PairedSource {
    pub address: String,
    pub generation: String,
    pub agent_id: Option<i64>,
}

#[derive(Clone)]
pub struct Client {
    /// Stable local identity. Never construct a network request from it.
    identity: String,
    endpoint: String,
    pub token: String,
    // Local early error only. Cloud independently enforces the active grant.
    pub(crate) address_only: bool,
    // Set only by a credential-checked local chat binding. A standalone
    // profile or an address supplied by the caller grants no extra access.
    pub(crate) paired: Option<PairedSource>,
    http: Arc<Transport>,
    rpc: Arc<tokio::sync::Mutex<Option<(Events, Instant)>>>,
}

fn network() -> Error {
    Error::local("network_error", "Could not confirm the SuproWire request.")
}
pub fn bad_response() -> Error {
    Error::local("bad_response", "Invalid response from SuproWire.")
}

fn transport(url: &str) -> Result<Transport> {
    let mut connector = HttpConnector::new();
    connector.set_connect_timeout(Some(Duration::from_secs(10)));
    let builder = HttpClient::builder(TokioExecutor::new());
    let http = if url.starts_with("https://") {
        connector.enforce_http(false);
        let tls = HttpsConnectorBuilder::new()
            .with_native_roots()?
            .https_only()
            .enable_http1()
            .wrap_connector(connector);
        Transport::Tls(builder.build(tls))
    } else {
        Transport::Local(builder.build(connector))
    };
    Ok(http)
}

fn authorization(key: &str) -> Result<header::HeaderValue> {
    let mut header =
        header::HeaderValue::from_str(&format!("Bearer {key}")).map_err(|_| bad_response())?;
    header.set_sensitive(true);
    Ok(header)
}

impl Transport {
    async fn post(&self, req: Request<Full<Bytes>>) -> Result<Response<Incoming>> {
        let res = match self {
            Transport::Local(http) => http.request(req).await,
            Transport::Tls(http) => http.request(req).await,
        }
        .map_err(|_| network())?;
        let status = res.status();
        if status.is_redirection() {
            return Err(Error::new(
                status.as_u16(),
                "redirect",
                "SuproWire redirects are disabled.",
            ));
        }
        if !status.is_success() {
            let error = json_response(res).await?;
            return Err(rejection(status.as_u16(), &error));
        }
        Ok(res)
    }
}

// Cloud account management has its own credential and fixed paths. Neither
// mailbox profiles nor command arguments can supply a remote destination.
pub(crate) struct CloudConnection {
    base: String,
    http: Transport,
}

impl CloudConnection {
    pub fn new(dev_server: Option<&str>) -> Result<Self> {
        let base = match dev_server {
            None => "https://cloud.suprowire.dev".to_owned(),
            Some(value) => {
                let address = value
                    .strip_prefix("http://")
                    .and_then(|host| host.parse::<std::net::SocketAddr>().ok())
                    .filter(|addr| addr.ip().is_loopback() && addr.port() != 0)
                    .ok_or_else(|| {
                        Error::invalid("Cloud test server (use http://127.0.0.1:PORT)")
                    })?;
                format!("http://{address}")
            }
        };
        Ok(Self {
            http: transport(&base)?,
            base,
        })
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    pub async fn post(&self, key: Option<&str>, args: Value) -> Result<Value> {
        let path = if key.is_some() { "command" } else { "start" };
        let mut req = Request::post(format!("{}/api/cli/{path}", self.base))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT_ENCODING, "identity")
            .header(header::CACHE_CONTROL, "no-store");
        if let Some(key) = key {
            req = req.header(header::AUTHORIZATION, authorization(key)?);
        }
        let body = serde_json::to_vec(&args).map_err(|_| Error::invalid("Cloud request"))?;
        let req = req
            .body(Full::new(Bytes::from(body)))
            .map_err(|_| network())?;
        timeout(Duration::from_secs(45), async {
            json_response(self.http.post(req).await?).await
        })
        .await
        .map_err(|_| network())?
    }
}

#[cfg(unix)]
pub async fn health(origin_url: &str) -> Result<Value> {
    let source = origin(origin_url)?;
    let url = cutover::endpoint(&source);
    let req = Request::get(format!("{url}/health"))
        .header(header::CACHE_CONTROL, "no-cache")
        .body(Full::new(Bytes::new()))
        .map_err(|_| network())?;
    // Never use a mailbox key or follow a redirect for version discovery.
    timeout(Duration::from_secs(8), async {
        let response = match transport(&url)? {
            Transport::Local(http) => http.request(req).await,
            Transport::Tls(http) => http.request(req).await,
        }
        .map_err(|_| network())?;
        if response.status() != 200 {
            return Err(network());
        }
        let data = read_bounded(response, 4096).await?;
        serde_json::from_slice(&data).map_err(|_| bad_response())
    })
    .await
    .map_err(|_| network())?
}

impl Client {
    pub fn new(url: &str, key: String) -> Result<Self> {
        let url = origin(url)?;
        if !token(&key) {
            return Err(Error::local(
                "invalid_profile",
                "Invalid profile credential.",
            ));
        }
        let endpoint = cutover::endpoint(&url).into_owned();
        let http = transport(&endpoint)?;
        Ok(Self {
            identity: url,
            endpoint,
            token: key,
            address_only: false,
            paired: None,
            http: Arc::new(http),
            rpc: Default::default(),
        })
    }

    pub fn identity(&self) -> &str {
        &self.identity
    }

    #[cfg(test)]
    pub fn simulate_cutover(&mut self, endpoint: &str) {
        self.endpoint = endpoint.to_owned();
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    fn authorization(&self) -> Result<header::HeaderValue> {
        authorization(&self.token)
    }

    pub(crate) fn check_scope(&self, action: &str) -> Result<()> {
        if self.address_only
            && !matches!(
                action,
                "me" | "agents" | "register" | "rename_agent" | "visibility"
            )
        {
            return Err(Error::local(
                "address_profile_limited",
                "This device profile can only list, create, rename and change the visibility of your own addresses. Use the original owner profile for this operation.",
            ));
        }
        Ok(())
    }

    pub async fn call(&self, action: &str, args: Value) -> Result<Value> {
        match action {
            "suprowire_send" | "suprowire_reply" => encryption::send(self, action, args).await,
            "suprowire_inbox" | "suprowire_thread" => encryption::page(self, action, args).await,
            "suprowire_identity" => encryption::identity(self, args).await,
            "suprowire_upload_image" => encryption::upload_image(self, args).await,
            "suprowire_get_image" => encryption::image(self, args).await,
            _ => self.raw_call(action, args).await,
        }
    }

    // Never put owner credentials in RPC frames, message arguments,
    // persisted retries, or uploads. Authenticate both principals on the
    // same pinned HTTP origin. Replies and receipts use the original thread.
    fn direct_source<'a>(&'a self, action: &str, args: &Value) -> Option<&'a str> {
        if !matches!(
            action,
            "suprowire_keys" | "suprowire_send" | "suprowire_delivery"
        ) || crate::workspace::tenant(self.endpoint()).is_err()
        {
            return None;
        }
        let source = suprowire::Address::parse(&self.paired.as_ref()?.address)?;
        let target = suprowire::Address::parse(args["to"].as_str()?)?;
        (target.owner == source.owner && source.namespace != target.namespace)
            .then_some(source.namespace)
    }

    fn direct_proof(&self, action: &str, source: &str) -> Result<Option<header::HeaderValue>> {
        let missing = || {
            Error::local(
                "no_project_sender",
                format!("Connect the owner profile for source workspace {source} on this device."),
            )
        };
        // Key discovery can overlap a disconnect, re-pairing or rename.
        // Recheck the local generation even for receipts, which require
        // only the agent bearer and the original conversation's grant.
        let expected = self.paired.as_ref().ok_or_else(missing)?;
        crate::pairing::verify_direct_source(&crate::pairing::db()?, self, expected)?;
        if action == "suprowire_delivery" {
            return Ok(None);
        }
        if let Some(device) = crate::cloud::device::sender(self.identity(), &expected.address)? {
            let mut proof = header::HeaderValue::from_str(&device.token).map_err(|_| missing())?;
            proof.set_sensitive(true);
            return Ok(Some(proof));
        }
        let path = crate::pairing::owner_path_for(Some(source), Some(self.identity()))
            .map_err(|e| if e.code == "no_owner" { missing() } else { e })?;
        if !path.try_exists()? || crate::cloud::device::address_profile(&path) {
            return Err(missing());
        }
        let owner = crate::profile::load(&path)?;
        if owner.identity() != self.identity() || owner.endpoint() != self.endpoint() {
            return Err(missing());
        }
        let mut value = header::HeaderValue::from_str(&owner.token).map_err(|_| missing())?;
        value.set_sensitive(true);
        Ok(Some(value))
    }

    pub async fn raw_call(&self, action: &str, args: Value) -> Result<Value> {
        self.check_scope(action)?;
        let source = self.direct_source(action, &args);
        if source.is_none()
            && suprowire::realtime(action)
            && let Some(data) = timeout(Duration::from_secs(45), self.exchange(action, &args))
                .await
                .map_err(|_| network())??
        {
            return Ok(data);
        }
        let body = serde_json::to_vec(&args).map_err(|_| Error::invalid("request"))?;
        drop(args);
        timeout(Duration::from_secs(45), async {
            let proof = match source {
                Some(ws) => self.direct_proof(action, ws)?,
                None => None,
            };
            let result = self.post(action, body, None, proof).await;
            if let (Some(ws), Err(e)) = (source, &result)
                && e.status == 403 && e.code == "sender_permission_required"
            {
                if action == "suprowire_delivery" {
                    return Err(Error::new(403, "sender_permission_required",
                        "The original conversation's sending permission is disabled. Check delivery with the sent message ID."));
                }
                let (base, org) = crate::workspace::tenant(self.endpoint())?;
                return Err(Error::new(403, "sender_permission_required", format!(
                    "Enable sending to your own agents from {ws} at {base}/cloud?team={org}&workspace={ws}&permission=sender#workspaces."
                )));
            }
            json_response(result?).await
        })
        .await
        .map_err(|_| network())?
    }

    pub async fn upload_file(&self, meta: &attachment::Upload, bytes: Vec<u8>) -> Result<Value> {
        encryption::upload(self, meta, attachment::BINARY, bytes).await
    }

    pub fn file_limit(&self) -> usize {
        if self.endpoint.contains("/t/") {
            attachment::CLOUD_MAX_BYTES
        } else {
            attachment::MAX_BYTES
        }
    }

    pub async fn raw_upload(
        &self,
        meta: &attachment::Upload,
        bytes: Vec<u8>,
        hash: &str,
    ) -> Result<Value> {
        let bytes = Bytes::from(bytes);
        let size = bytes.len();
        if size <= attachment::MAX_BYTES {
            return self
                .upload_part(attachment::encode(meta)?, bytes, false)
                .await;
        }
        // Split only the transport. Every part is a view into the same
        // ciphertext, with a single authenticated file descriptor and tag.
        let count = size.div_ceil(attachment::PART_BYTES);
        let mut part = 0;
        loop {
            let (start, length) = attachment::part_bounds(size as u64, part)?;
            let end = start + length;
            let header = attachment::encode(&json!({
                "filename":meta.filename, "idempotency_key":meta.idempotency_key,
                "size_bytes":size, "sha256":hash, "part":part,
            }))?;
            let reply = self
                .upload_part(header, bytes.slice(start..end), true)
                .await?;
            // A retry can recover a committed result on its first request.
            if end == size || reply["replayed"] == true {
                if !reply["replayed"].is_boolean()
                    || !reply["attachment"].is_object()
                    || reply.get("next_part").is_some()
                {
                    return Err(bad_response());
                }
                return Ok(reply);
            }
            // An explicit retry starts at zero. The server may have retained
            // a longer prefix under this exact key, size and ciphertext hash.
            let next = reply["next_part"].as_u64().ok_or_else(bad_response)?;
            if next <= part as u64 || next >= count as u64 || reply != json!({"next_part":next}) {
                return Err(bad_response());
            }
            part = next as usize;
        }
    }

    // Cloud serializes file and image transfers per organization. Retry only
    // the current idempotent request, never a message or the entire file.
    async fn retry_transfer(&self, multipart: bool, attempt: usize, error: Error) -> Result<()> {
        let delays: &[u64] = match (error.status, error.code.as_str()) {
            // Give another sender up to 12 seconds to finish its part.
            (503, "busy") if self.file_limit() == attachment::CLOUD_MAX_BYTES => {
                &[150, 450, 900, 1500, 2000, 3000, 4000]
            }
            (503, "storage_unavailable") | (0, "network_error") if multipart => &[150, 450, 900],
            _ => return Err(error),
        };
        let Some(&delay) = delays.get(attempt) else {
            return Err(error);
        };
        tokio::time::sleep(Duration::from_millis(delay)).await;
        Ok(())
    }

    async fn upload_part(&self, header: String, bytes: Bytes, multipart: bool) -> Result<Value> {
        let mut attempt = 0;
        loop {
            let result = timeout(TRANSFER_TIMEOUT, async {
                let res = self
                    .post(
                        "suprowire_upload_file",
                        bytes.clone(),
                        Some(header.clone()),
                        None,
                    )
                    .await?;
                json_response(res).await
            })
            .await
            .unwrap_or_else(|_| Err(network()));
            match result {
                Ok(reply) => return Ok(reply),
                Err(error) => self.retry_transfer(multipart, attempt, error).await?,
            }
            attempt += 1;
        }
    }

    pub async fn get_file(&self, id: &str) -> Result<(Value, Vec<u8>)> {
        encryption::download(self, id, false).await
    }

    pub async fn raw_download(
        &self,
        id: &str,
        size: usize,
        hash: &str,
    ) -> Result<(Value, Vec<u8>)> {
        if !canonical_id(id) {
            return Err(Error::invalid("attachment_id"));
        }
        if size > self.file_limit() {
            return Err(bad_response());
        }
        // Bound both allocation and request count by the signed descriptor,
        // never by a size or continuation token supplied in a response.
        let multipart = size > attachment::MAX_BYTES;
        let mut bytes = crate::attachments::file_buffer(size)?;
        let mut info = Value::Null;
        loop {
            let mut args = json!({"attachment_id":id});
            let end = if multipart {
                args["part"] = json!(bytes.len() / attachment::PART_BYTES);
                (bytes.len() + attachment::PART_BYTES).min(size)
            } else {
                size
            };
            let start = bytes.len();
            let mut attempt = 0;
            loop {
                let result = timeout(TRANSFER_TIMEOUT, async {
                    let res = self
                        .post("suprowire_get_file", args.to_string(), None, None)
                        .await?;
                    let header = file_header(&res)?;
                    if header["id"] != id
                        || header["size_bytes"] != size
                        || header["sha256"] != hash
                        || (!info.is_null() && info != header)
                    {
                        return Err(bad_response());
                    }
                    append_bounded(res, &mut bytes, end).await?;
                    Ok(header)
                })
                .await
                .unwrap_or_else(|_| Err(network()));
                match result {
                    Ok(header) => {
                        info = header;
                        break;
                    }
                    Err(error) => {
                        // Replace a partial response without losing completed parts.
                        bytes.truncate(start);
                        self.retry_transfer(multipart, attempt, error).await?;
                        attempt += 1;
                    }
                }
            }
            if bytes.len() != end {
                return Err(bad_response());
            }
            if end == size {
                break;
            }
        }
        if suprowire::sha256(&bytes) != hash {
            return Err(bad_response());
        }
        Ok((info, bytes))
    }

    async fn post(
        &self,
        action: &str,
        body: impl Into<Bytes>,
        meta: Option<String>,
        proof: Option<header::HeaderValue>,
    ) -> Result<Response<Incoming>> {
        if action.is_empty() || !action.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
            return Err(Error::invalid("action"));
        }
        let mut request = Request::post(format!("{}/v1/{action}", self.endpoint))
            .header(header::ACCEPT_ENCODING, "identity");
        request = if let Some(header) = meta {
            request
                .header(header::CONTENT_TYPE, attachment::BINARY)
                .header(attachment::HEADER, header)
        } else {
            request.header(header::CONTENT_TYPE, "application/json")
        };
        if action == "suprowire_inbox" && crate::workspace::tenant(self.endpoint()).is_ok() {
            request = request.header("suprowire-direct", "1");
        }
        if let Some(value) = proof {
            request = request.header("suprowire-owner", value);
        }
        request = request.header(header::AUTHORIZATION, self.authorization()?);
        let req = request
            .body(Full::new(body.into()))
            .map_err(|_| network())?;
        self.http.post(req).await
    }

    // One in-flight RPC per connection. Taking the socket out of the pool
    // discards it on cancellation or any uncertain response. Never replay a
    // submitted write over HTTP after a socket failure.
    async fn exchange(&self, action: &str, args: &Value) -> Result<Option<Value>> {
        use tungstenite::Message;
        let mut slot = self.rpc.lock().await;
        let mut socket = if let Some((socket, _)) = slot
            .take()
            .filter(|(_, t)| t.elapsed() < Duration::from_secs(30))
        {
            socket
        } else {
            match self.socket("rpc", MAX_RESPONSE, None, None).await {
                Ok(ws) => ws,
                // Older servers support authenticated HTTP and only the events socket.
                // A new edge Worker forwarding an upgrade to an older Durable
                // Object can receive 415 until that object has switched versions.
                Err(e) if e.code == "handshake" && matches!(e.status, 404 | 405 | 415 | 426) => {
                    return Ok(None);
                }
                Err(e) if e.code == "handshake" && e.status == 410 => {
                    // A WebSocket upgrade has no reliable error body. Check
                    // this credential over HTTP without replaying the action.
                    if let Err(reason) = self.post("me", "{}", None, None).await
                        && reason.status == 410
                        && reason.code == "project_return_retired"
                    {
                        return Err(reason);
                    }
                    return Err(e);
                }
                Err(e) => return Err(e),
            }
        };
        let request = json!({"action":action,"args":args}).to_string();
        socket
            .send(Message::Text(request.into()))
            .await
            .map_err(|_| network())?;
        let response: Value = loop {
            match socket.next().await {
                Some(Ok(Message::Ping(_))) => socket.flush().await.map_err(|_| network())?,
                Some(Ok(Message::Pong(_))) => continue,
                Some(Ok(Message::Text(text))) => {
                    break serde_json::from_str(&text).map_err(|_| bad_response())?;
                }
                _ => return Err(network()),
            }
        };
        if let Some(data) = response.get("data").filter(|d| d.is_object()) {
            *slot = Some((socket, Instant::now()));
            return Ok(Some(data.clone()));
        }
        let status = response["status"]
            .as_u64()
            .filter(|s| (400..=599).contains(s))
            .ok_or_else(bad_response)? as u16;
        Err(rejection(status, &response))
    }
    pub async fn events(&self, client: &str, pairing: Option<&str>) -> Result<Events> {
        self.socket("events", 4096, Some(client), pairing).await
    }
    fn socket_request(
        &self,
        route: &str,
        client: Option<&str>,
        pairing: Option<&str>,
    ) -> Result<Request<()>> {
        let url = format!("{}/v1/{route}", self.endpoint.replacen("http", "ws", 1));
        let mut req = url.into_client_request().map_err(|_| network())?;
        req.headers_mut()
            .insert(header::AUTHORIZATION, self.authorization()?);
        if crate::workspace::tenant(self.endpoint()).is_ok() {
            req.headers_mut()
                .insert("suprowire-direct", header::HeaderValue::from_static("1"));
        }
        if let Some(kind) = client {
            if self.endpoint.starts_with(cutover::CLOUD) {
                req.headers_mut().insert(
                    "suprowire-version",
                    header::HeaderValue::from_static(suprowire::VERSION),
                );
            }
            req.headers_mut().insert(
                "suprowire-client",
                kind.parse().map_err(|_| Error::invalid("client"))?,
            );
        }
        if let Some(digest) = pairing {
            req.headers_mut()
                .insert("suprowire-activity", header::HeaderValue::from_static("1"));
            if crate::workspace::tenant(&self.endpoint).is_ok() {
                req.headers_mut().insert(
                    "suprowire-activity-info",
                    header::HeaderValue::from_static("1"),
                );
            }
            req.headers_mut().insert(
                "suprowire-pairing",
                digest.parse().map_err(|_| Error::invalid("pairing"))?,
            );
        }
        Ok(req)
    }
    async fn socket(
        &self,
        route: &str,
        limit: usize,
        client: Option<&str>,
        pairing: Option<&str>,
    ) -> Result<Events> {
        let req = self.socket_request(route, client, pairing)?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(limit))
            .max_frame_size(Some(limit));
        match timeout(
            Duration::from_secs(10),
            connect_async_with_config(req, Some(config), true),
        )
        .await
        {
            Ok(Ok((socket, _))) => Ok(socket),
            Ok(Err(tungstenite::Error::Http(res))) => {
                let status = res.status();
                if status.is_redirection() {
                    return Err(Error::new(
                        status.as_u16(),
                        "redirect",
                        "SuproWire redirects are disabled.",
                    ));
                }
                Err(Error::new(
                    status.as_u16(),
                    "handshake",
                    format!("WebSocket handshake failed ({status})."),
                ))
            }
            _ => Err(network()),
        }
    }
}

pub(crate) fn retired_project_return() -> Error {
    Error::new(
        410,
        "project_return_retired",
        "The private return address is no longer active. To enable questions from other project chats again, disconnect and reconnect the original paired chat with its existing address.",
    )
}

// Server-provided free text can contain credentials.
fn rejection(status: u16, error: &Value) -> Error {
    let code = error["error"]["code"]
        .as_str()
        .filter(|s| {
            (1..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
        })
        .unwrap_or("request_failed");
    let detail = match code {
        "key_changed" => "This device has different mailbox keys. Restore the recovery file or obtain a new device link. Without a backup you lose access to earlier encrypted mail.".to_owned(),
        "recipient_key_changed" => "The recipient's key changed. Verify their fingerprint before sending a new message.".to_owned(),
        "encryption_required" => "Upgrade both SuproWire clients to send encrypted mail.".to_owned(),
        "ambiguous_recipient" => {
            "Several contacts match. Check contacts and ask which address to use.".to_owned()
        }
        "pairing_unavailable" => "No confirmed chat for this address. Check the address and let the updated receiver connect.".to_owned(),
        "pairing_changed" => "The chat changed. Verify the current pairing before granting access.".to_owned(),
        "project_return_retired" if status == 410 => return retired_project_return(),
        "namespace_admin_required" => "The chat must belong to an active namespace administrator.".to_owned(),
        "upgrade_required" => "Update SuproWire on this device to receive messages between Cloud workspaces.".to_owned(),
        "recipient_upgrade_required" => "Update SuproWire on the receiving device and let it connect before sending between workspaces.".to_owned(),
        "device_not_active" => "Check 'suprowire cloud authorization WORKSPACE'. This device needs an active permission.".to_owned(),
        "conversation_closed" => "The original sending permission ended. This conversation is closed to new replies. Its history is still available.".to_owned(),
        "sender_owner_required" => "Use a paired chat and its matching organization owner profile to send across workspaces.".to_owned(),
        "invalid_recipient" => "No available contact matches this address.".to_owned(),
        "invalid_invitation" => "The link is invalid, expired or already used.".to_owned(),
        _ => format!("SuproWire rejected the request ({status}, {code})."),
    };
    Error::new(status, code, detail)
}

fn file_header(res: &Response<Incoming>) -> Result<Value> {
    if res
        .headers()
        .get(header::CONTENT_TYPE)
        .is_none_or(|v| v != attachment::BINARY)
        || res.headers().contains_key(header::CONTENT_ENCODING)
    {
        return Err(bad_response());
    }
    let mut headers = res.headers().get_all(attachment::HEADER).iter();
    let header = headers
        .next()
        .and_then(|v| v.to_str().ok())
        .filter(|_| headers.next().is_none())
        .ok_or_else(bad_response)?;
    attachment::decode(header).map_err(|_| bad_response())
}

async fn read_bounded(res: Response<Incoming>, limit: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    append_bounded(res, &mut bytes, limit).await?;
    Ok(bytes)
}

async fn append_bounded(res: Response<Incoming>, bytes: &mut Vec<u8>, limit: usize) -> Result<()> {
    let len = res
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok()?.parse::<usize>().ok())
        .unwrap_or_default();
    if len > limit - bytes.len() {
        return Err(bad_response());
    }
    let mut body = res.into_body();
    bytes.reserve_exact(len);
    while let Some(frame) = body.frame().await {
        if let Ok(chunk) = frame.map_err(|_| network())?.into_data() {
            if chunk.len() > limit - bytes.len() {
                return Err(bad_response());
            }
            bytes.extend_from_slice(&chunk);
        }
    }
    Ok(())
}

async fn json_response(res: Response<Incoming>) -> Result<Value> {
    let bytes = read_bounded(res, MAX_RESPONSE).await?;
    let value: Value = serde_json::from_slice(&bytes).map_err(|_| bad_response())?;
    if !value.is_object() {
        return Err(bad_response());
    }
    Ok(value)
}

#[cfg(test)]
mod endpoint_tests {
    use super::*;

    #[test]
    fn closed_thread_does_not_prompt_the_recipient_to_authorize_a_device() {
        let err = rejection(
            403,
            &json!({"error":{"code":"conversation_closed","message":"untrusted"}}),
        );
        assert_eq!(err.code, "conversation_closed");
        assert!(err.message.contains("closed to new replies"));
        assert!(!err.message.contains("untrusted"));
        assert!(!err.message.contains("cloud authorization"));
    }

    #[test]
    fn direct_requests_only_select_a_paired_chat_for_its_exact_remote_recipient() {
        let cloud = format!("{}{}", cutover::CLOUD, "a".repeat(32));
        let mut c = Client::new(&cloud, suprowire::new_token().unwrap()).unwrap();
        let to = json!({"to":"alice/shop/code"});
        assert_eq!(c.direct_source("suprowire_send", &to), None);
        c.paired = Some(PairedSource {
            address: "alice/work/code".into(),
            generation: "test".into(),
            agent_id: Some(1),
        });
        for action in ["suprowire_send", "suprowire_keys", "suprowire_delivery"] {
            assert_eq!(c.direct_source(action, &to), Some("work"));
            assert_eq!(
                c.direct_source(action, &json!({"to":"alice/code"})),
                Some("work")
            );
            for target in ["bob/shop/code", "alice/work/dev", "code", "alice:code"] {
                assert_eq!(c.direct_source(action, &json!({"to":target})), None);
            }
            assert_eq!(c.direct_source(action, &json!({"thread_id":"x"})), None);
        }
        for action in [
            "suprowire_reply",
            "suprowire_inbox",
            "register",
            "suprowire_upload_file",
        ] {
            assert_eq!(c.direct_source(action, &to), None);
        }
        c.simulate_cutover("https://server.example.org");
        assert_eq!(c.direct_source("suprowire_send", &to), None);
    }

    #[tokio::test]
    async fn cloud_connections_and_invitations_use_the_wire_endpoint_only() {
        let cloud = format!("{}{}", cutover::CLOUD, "a".repeat(32));
        let mut client = Client::new(&cloud, suprowire::new_token().unwrap()).unwrap();
        // Simulate a distinct legacy local pin. No outbound connection.
        client.identity = "https://retired.example.org".into();
        let event = client
            .socket_request("events", Some("codex"), None)
            .unwrap();
        let rpc = client.socket_request("rpc", None, None).unwrap();
        let ws = cloud.replacen("https", "wss", 1);
        assert_eq!(event.uri().to_string(), format!("{ws}/v1/events"));
        assert_eq!(rpc.uri().to_string(), format!("{ws}/v1/rpc"));
        assert_eq!(event.headers()["suprowire-version"], suprowire::VERSION);
        assert!(!rpc.headers().contains_key("suprowire-version"));
        assert_eq!(rpc.headers()["suprowire-direct"], "1");
        assert_eq!(event.headers()["suprowire-direct"], "1");
        assert!(!rpc.headers().contains_key("suprowire-owner"));
        let paired = client
            .socket_request("events", Some("codex"), Some("digest"))
            .unwrap();
        for header in ["suprowire-activity", "suprowire-activity-info"] {
            assert_eq!(paired.headers()[header], "1");
            assert!(!event.headers().contains_key(header));
            assert!(!rpc.headers().contains_key(header));
        }
        let invite = crate::invitation::account_link(
            &client,
            "alice",
            json!({"namespace":"design","owner":"alice",
                "invitation":suprowire::new_token().unwrap(),"expires_at":"later"}),
            false,
        )
        .unwrap();
        assert!(
            invite["link"]
                .as_str()
                .unwrap()
                .starts_with(&format!("{cloud}/pair#"))
        );
        assert!(!invite.to_string().contains(client.identity()));

        let local = Client::new("http://127.0.0.1:8000", suprowire::new_token().unwrap()).unwrap();
        let req = local
            .socket_request("events", Some("claude"), None)
            .unwrap();
        assert!(!req.headers().contains_key("suprowire-version"));
        let org = "0123456789abcdef0123456789abcdef";
        for (endpoint, diagnostics) in [
            ("http://127.0.0.1:8000".to_owned(), false),
            (format!("http://127.0.0.1:8000/t/{org}"), true),
            (
                format!("https://cloud.suprowire.dev.example.org/t/{org}"),
                false,
            ),
        ] {
            let client = Client::new(&endpoint, suprowire::new_token().unwrap()).unwrap();
            let req = client
                .socket_request("events", Some("claude"), Some("digest"))
                .unwrap();
            assert_eq!(req.headers()["suprowire-activity"], "1");
            assert_eq!(
                req.headers().contains_key("suprowire-activity-info"),
                diagnostics
            );
        }
    }

    #[tokio::test]
    async fn http_uses_the_effective_server_with_its_tenant_prefix() {
        use crate::tests::server;
        use axum::{Json, Router, routing::post};
        use suprowire::new_token;
        let path = "/t/0123456789abcdef0123456789abcdef";
        let app = Router::new().route(
            &format!("{path}/v1/me"),
            post(|| async { Json(json!({"owner":"alice"})) }),
        );
        let mut client = Client::new(
            &format!("{}{path}", server(app).await),
            new_token().unwrap(),
        )
        .unwrap();
        client.identity = "http://127.0.0.1:1".into();
        assert_eq!(
            client.call("me", json!({})).await.unwrap()["owner"],
            "alice"
        );
    }
}
