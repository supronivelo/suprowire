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

#[wasm_bindgen]
pub fn schema(upgrade: bool) -> String {
    if upgrade {
        database_schema::UPGRADE
    } else {
        database_schema::CURRENT
    }
    .into()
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
    let a = accounts::authenticate(&Connection(sql), key).map_err(failure)?;
    Ok(format!("{}/{}", a.namespace, a.address))
}

#[wasm_bindgen]
pub fn observe(
    sql: Function,
    key: &str,
    client: &str,
    pairing: Option<String>,
) -> std::result::Result<(), JsValue> {
    accounts::observe(&Connection(sql), key, client, pairing.as_deref()).map_err(failure)
}

#[wasm_bindgen]
pub fn request(
    sql: Function,
    key: &str,
    route: &str,
    bytes: &[u8],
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
    let result = protocol::call(&Connection(sql), key, action, args).map_err(failure)?;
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
    let db = Connection(sql);
    let agent = accounts::authenticate(&db, key).map_err(failure)?;
    let meta = attachment::decode(header).map_err(failure)?;
    let result = mailbox::upload_file(&db, &agent, &meta, bytes).map_err(failure)?;
    Ok(result.to_string())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GetFile {
    attachment_id: String,
}

fn read_file(sql: Function, key: &str, bytes: &[u8]) -> Result<Array> {
    let db = Connection(sql);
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
pub fn rpc(sql: Function, key: &str, bytes: &[u8]) -> std::result::Result<String, JsValue> {
    let (action, args) = protocol::decode_rpc(bytes).map_err(failure)?;
    let result = protocol::call(&Connection(sql), key, &action, args).map_err(failure)?;
    let notify = result
        .recipient
        .map(|(ws, address)| format!("{ws}/{address}"));
    Ok(json!({"data":result.data,"notify":notify}).to_string())
}
