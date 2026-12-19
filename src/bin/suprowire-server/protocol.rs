//! Shared v1 wire protocol. Each call runs inside a single storage transaction.
use crate::{accounts, db::Connection, mailbox};
use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use serde_json::Value;
use std::fmt;
use suprowire::Result;

// Every valid v1 request is a flat object (the sole array field contains UUIDs).
// A plain Value would silently accept a second token or recipient.
pub struct Arguments(pub Value);
impl<'de> Deserialize<'de> for Arguments {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct Object;
        impl<'de> Visitor<'de> for Object {
            type Value = Arguments;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a JSON object")
            }
            fn visit_map<A: MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<Arguments, A::Error> {
                let mut args = serde_json::Map::new();
                while let Some(k) = map.next_key::<String>()? {
                    if args.contains_key(&k) {
                        return Err(serde::de::Error::custom("duplicate key"));
                    }
                    args.insert(k, map.next_value()?);
                }
                Ok(Arguments(Value::Object(args)))
            }
        }
        d.deserialize_map(Object)
    }
}

pub fn operation(route: &str) -> &str {
    match route {
        "rename_namespace" | "rename_agent" | "claim" | "namespaces" | "create_namespace"
        | "confirm_chat" | "forget_chat" | "chat_role" | "delete_namespace" | "members"
        | "set_role" | "server_role" | "me" | "enroll" | "disable_member" | "recover_member"
        | "restore" | "agents" | "register" | "rotate" | "revoke" | "visibility" | "invite"
        | "delete_agent" | "invite_device" | "check_device" | "redeem_device"
        | "rename_computer" => route,
        _ => match route.strip_prefix("suprowire_") {
            Some(
                op @ ("identity" | "keys" | "send" | "reply" | "inbox" | "thread" | "acknowledge"
                | "delivery" | "delivered" | "upload_image" | "get_image"),
            ) => op,
            _ => "unknown",
        },
    }
}

pub type Address = (String, String);
pub struct Outcome {
    pub data: Value,
    pub recipient: Option<Address>,
}

pub fn call(db: &Connection, key: &str, action: &str, args: Value) -> Result<Outcome> {
    let mut recipient = None;
    let data = match action {
        "confirm_chat" | "forget_chat" => crate::chat_access::lifecycle(db, key, action, args)?,
        "enroll" | "restore" => accounts::enroll(db, key, args, action == "restore")?,
        "claim" => crate::administration::claim(db, key, args)?,
        "check_device" => crate::devices::check(db, key, args)?,
        "redeem_device" => crate::devices::redeem(db, key, args)?,
        "delete_namespace" => crate::administration::delete_namespace(db, key, args)?,
        "identity" | "keys" | "send" | "reply" | "inbox" | "thread" | "acknowledge"
        | "delivery" | "delivered" | "upload_image" | "get_image" => {
            let agent = accounts::authenticate(db, key)?;
            let data = mailbox::dispatch(db, &agent, action, args)?;
            if matches!(action, "send" | "reply") && data["replayed"] == false {
                let target = data["message"]["recipient"].as_str().unwrap();
                let address = suprowire::Address::parse(target)
                    .ok_or_else(|| suprowire::Error::invalid("recipient"))?;
                recipient = Some((address.namespace.to_owned(), target.to_owned()));
            }
            data
        }
        _ => accounts::manage(db, key, action, args)?,
    };
    Ok(Outcome { data, recipient })
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    action: String,
    args: Arguments,
}

pub fn decode_rpc(bytes: &[u8]) -> Result<(String, Value)> {
    if bytes.len() > 256 * 1024 {
        return Err(suprowire::Error::new(
            413,
            "too_large",
            "WebSocket request too large.",
        ));
    }
    let frame: Frame = serde_json::from_slice(bytes)
        .map_err(|_| suprowire::Error::invalid("WebSocket request"))?;
    if !suprowire::realtime(&frame.action) {
        return Err(suprowire::Error::invalid("WebSocket action"));
    }
    Ok((operation(&frame.action).into(), frame.args.0))
}
