//! WebAssembly entry points. Throwing on any error rolls back transactionSync.
#[path = "../../src/bin/suprowire-server/accounts.rs"]
mod accounts;
#[path = "../../src/bin/suprowire-server/administration.rs"]
mod administration;
#[path = "../../src/bin/suprowire-server/chat_access.rs"]
mod chat_access;
#[path = "../../src/bin/suprowire-server/schema.rs"]
mod database_schema;
mod db;
#[path = "../../src/bin/suprowire-server/devices.rs"]
mod devices;
#[path = "../../src/bin/suprowire-server/mailbox.rs"]
mod mailbox;
mod multipart;
#[path = "../../src/bin/suprowire-server/protocol.rs"]
mod protocol;

use db::Connection;
use js_sys::{Array, Function, Uint8Array};
use serde::Deserialize;
use serde_json::json;
use suprowire::{Error, Result, attachment, sha256};
use wasm_bindgen::prelude::*;

fn failure(e: Error) -> JsValue {
    json!({"status": e.status, "error": {"code":e.code,"message":e.message}})
        .to_string()
        .into()
}

/// A Durable Object last opened by a 2.x core converts once before the 3.0 schema.
#[wasm_bindgen]
pub fn schema(add_creation_type: bool, from_2_4: bool) -> String {
    let mut sql = String::new();
    if add_creation_type {
        sql.push_str(database_schema::ADD_CREATION_TYPE);
    }
    if from_2_4 {
        sql.push_str(database_schema::FROM_2_4);
    }
    sql.push_str(database_schema::CURRENT);
    sql
}

#[wasm_bindgen]
pub fn cloud_file_limit() -> usize {
    suprowire::attachment::CLOUD_MAX_BYTES
}

/// The Worker refuses clients with the same rule as the Rust server.
#[wasm_bindgen]
pub fn supported_client(version: Option<String>) -> bool {
    suprowire::supported_client(version.as_deref())
}

#[wasm_bindgen]
pub fn version() -> String {
    suprowire::VERSION.into()
}

#[wasm_bindgen]
pub fn pair_page() -> String {
    suprowire::PAIR_PAGE.into()
}

#[wasm_bindgen]
pub fn subscriber(sql: Function, key: &str) -> std::result::Result<String, JsValue> {
    let a = accounts::authenticate(&Connection(sql, None), key).map_err(failure)?;
    Ok(format!("{}/{}", a.namespace, a.address))
}

#[wasm_bindgen]
pub fn observe(
    sql: Function,
    key: &str,
    client: &str,
    pairing: Option<String>,
    computer: Option<String>,
) -> std::result::Result<(), JsValue> {
    accounts::observe(
        &Connection(sql, None),
        key,
        client,
        pairing.as_deref(),
        computer.as_deref(),
    )
    .map_err(failure)
}

#[wasm_bindgen]
pub fn request(
    sql: Function,
    key: &str,
    route: &str,
    bytes: &[u8],
    direct: Option<Function>,
) -> std::result::Result<String, JsValue> {
    let protocol::Arguments(args) = serde_json::from_slice(bytes).map_err(|_| {
        failure(Error::new(
            400,
            "invalid_json",
            "Expected a JSON object with unique keys.",
        ))
    })?;
    let action = protocol::operation(route);
    let new_key = args["token"].as_str().map(sha256);
    let result = protocol::call(&Connection(sql, direct), key, action, args).map_err(failure)?;
    let notify = result
        .recipient
        .map(|(ws, address)| format!("{ws}/{address}"));
    let disconnect = (matches!(action, "rotate" | "revoke" | "redeem_device")
        || (action == "delete_agent" && result.data["changed"] == true))
        .then(|| {
            format!(
                "{}/{}",
                result.data["namespace"].as_str().unwrap(),
                result.data["agent"].as_str().unwrap()
            )
        });
    let renamed =
        matches!(action, "rename_namespace" | "rename_agent") && result.data["changed"] == true;
    let deleted_namespace = (action == "delete_namespace" && result.data["changed"] == true)
        .then(|| &result.data["namespace_id"]);
    // The transport only returns data. Hints and key digests stay in the object.
    Ok(
        json!({"data":result.data, "notify":notify,"disconnect":disconnect,"keep":new_key,"deletedNamespace":deleted_namespace,"renamed":renamed})
            .to_string(),
    )
}

#[wasm_bindgen]
pub fn upload(
    sql: Function,
    key: &str,
    header: &str,
    bytes: &[u8],
) -> std::result::Result<String, JsValue> {
    let db = Connection(sql, None);
    let agent = accounts::authenticate(&db, key).map_err(failure)?;
    let meta = attachment::decode(header).map_err(failure)?;
    let result = mailbox::upload_file(&db, &agent, &meta, bytes).map_err(failure)?;
    Ok(result.to_string())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImageUpload {
    filename: String,
    mime_type: String,
    data_base64: String,
    idempotency_key: String,
}

// R2 is asynchronous, unlike the SQLite transactions used by the private
// Worker. Validate the complete request before creating any external object.
fn validate_upload(
    db: &Connection,
    key: &str,
    header: Option<String>,
    body: &[u8],
) -> Result<Array> {
    let agent = accounts::authenticate(db, key)?;
    let decoded;
    let (filename, mime, idempotency_key, bytes) = if let Some(header) = header {
        let meta = match attachment::decode(&header)? {
            multipart::Upload::Whole(meta) => meta,
            multipart::Upload::Part(meta) => return meta.stage(db, &agent, body.len()),
        };
        meta.validate()?;
        if body.len() > attachment::MAX_BYTES {
            return Err(attachment::too_large());
        }
        (
            meta.filename,
            attachment::BINARY.to_owned(),
            meta.idempotency_key,
            body,
        )
    } else {
        let image: ImageUpload =
            serde_json::from_slice(body).map_err(|_| Error::invalid("request"))?;
        decoded = mailbox::decode_image(
            &image.filename,
            &image.mime_type,
            &image.data_base64,
            &image.idempotency_key,
        )?;
        (
            image.filename,
            image.mime_type,
            image.idempotency_key,
            decoded.as_slice(),
        )
    };
    // The hosted quota is pooled and enforced at commit by the team object.
    let hash = sha256(bytes);
    let prior = mailbox::check_attachment(
        db,
        &agent,
        &filename,
        &mime,
        (&hash, bytes.len()),
        &idempotency_key,
        i64::MAX,
    )?;
    let result = Array::new();
    result.push(
        &json!({
            "prior":prior, "agent_id":agent.id, "idempotency_key":idempotency_key,
            "filename":filename, "mime_type":mime, "sha256":hash
        })
        .to_string()
        .into(),
    );
    if mime != attachment::BINARY && prior.is_none() {
        result.push(&Uint8Array::from(bytes));
    }
    Ok(result)
}

#[wasm_bindgen]
pub fn stage_upload(
    sql: Function,
    key: &str,
    header: Option<String>,
    body: &[u8],
) -> std::result::Result<Array, JsValue> {
    validate_upload(&Connection(sql, None), key, header, body).map_err(failure)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GetFile {
    attachment_id: String,
}

#[wasm_bindgen]
pub fn authorize_download(
    sql: Function,
    key: &str,
    body: &[u8],
    image_only: bool,
) -> std::result::Result<Array, JsValue> {
    let db = Connection(sql, None);
    let agent = accounts::authenticate(&db, key).map_err(failure)?;
    let args: multipart::Download =
        serde_json::from_slice(body).map_err(|_| failure(Error::invalid("request")))?;
    let (info, _) =
        mailbox::attachment_row(&db, &agent, &args.attachment_id, image_only).map_err(failure)?;
    let result = Array::of2(
        &info.to_string().into(),
        &attachment::encode(&info).map_err(failure)?.into(),
    );
    if let Some(range) = args.range(&info).map_err(failure)? {
        result.push(&range.into());
    }
    Ok(result)
}

fn read_file(sql: Function, key: &str, bytes: &[u8]) -> Result<Array> {
    let db = Connection(sql, None);
    let agent = accounts::authenticate(&db, key)?;
    let args: GetFile = serde_json::from_slice(bytes).map_err(|_| Error::invalid("request"))?;
    let (meta, data) = mailbox::get_attachment(&db, &agent, &args.attachment_id, false)?;
    Ok(Array::of2(
        &attachment::encode(&meta)?.into(),
        &Uint8Array::from(data.as_slice()),
    ))
}

#[wasm_bindgen]
pub fn download(sql: Function, key: &str, bytes: &[u8]) -> std::result::Result<Array, JsValue> {
    read_file(sql, key, bytes).map_err(failure)
}

#[wasm_bindgen]
pub fn rpc(
    sql: Function,
    key: &str,
    bytes: &[u8],
    direct: Option<Function>,
) -> std::result::Result<String, JsValue> {
    let (action, args) = protocol::decode_rpc(bytes).map_err(failure)?;
    let result = protocol::call(&Connection(sql, direct), key, &action, args).map_err(failure)?;
    let notify = result
        .recipient
        .map(|(ws, address)| format!("{ws}/{address}"));
    // Keep the decoded action hint outside the client-visible data.
    Ok(json!({
        "data":result.data,"notify":notify,
        "identity":action == "identity","keys":action == "keys","inbox":action == "inbox"
    })
    .to_string())
}
