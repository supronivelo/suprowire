//! A static MCP App. Per-message data travels only in the authorized tool result.
use crate::pairing::Host;
use serde_json::{Value, json};

pub(super) const URI: &str = "ui://suprowire/message-v1.html";
const MIME: &str = "text/html;profile=mcp-app";
const UI: &str = "io.modelcontextprotocol/ui";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Support {
    Text,
    Inferred,
    Declared,
}

pub(super) fn negotiate(paired: Option<Host>, client: &Value, capabilities: &Value) -> Support {
    let extensions = capabilities.get("extensions");
    match extensions.and_then(|ext| ext.get(UI)) {
        Some(ui) if supports_html(ui) => Support::Declared,
        // `codex queue --resume` can start the thread before Desktop attaches.
        // Its MCP client keeps the original capabilities. Offer the static view
        // alongside text, without treating this as evidence the view was read.
        None if paired == Some(Host::Codex)
            && client["name"] == "codex-mcp-client"
            && capabilities.is_object()
            && extensions.is_none_or(Value::is_object) =>
        {
            Support::Inferred
        }
        _ => Support::Text,
    }
}

fn supports_html(ui: &Value) -> bool {
    ui.is_object()
        && ui.get("mimeTypes").is_none_or(|types| {
            types
                .as_array()
                .is_some_and(|types| types.iter().any(|t| t == MIME))
        })
}

pub(super) fn capabilities(enabled: bool) -> Value {
    if enabled {
        json!({"tools":{},"resources":{}})
    } else {
        json!({"tools":{}})
    }
}

pub(super) fn decorate(tools: &mut [Value]) {
    for tool in tools {
        // Only the existing sender-authorized, read-only lookup is exposed to the view.
        let ui = match tool["name"].as_str() {
            Some(
                "suprowire_send" | "suprowire_reply" | "suprowire_incoming" | "suprowire_respond",
            ) => {
                json!({"visibility":["model"], "resourceUri":URI, "preferredModelDisplayMode":"inline"})
            }
            Some("suprowire_delivery") => json!({"visibility":["model","app"]}),
            _ => json!({"visibility":["model"]}),
        };
        tool["_meta"] = json!({"ui":ui});
    }
}

pub(super) fn list() -> Value {
    json!({"resources":[{
        "uri":URI, "name":"SuproWire message", "mimeType":MIME, "_meta":{"ui":{}}
    }]})
}

pub(super) fn read() -> Value {
    let html = include_str!("message.html")
        .replace("/* bubble.css */", include_str!("bubble.css"))
        .replace("/* message.js */", include_str!("message.js"));
    json!({"contents":[{
        "uri":URI, "mimeType":MIME, "text":html,
        "_meta":{"ui":{"prefersBorder":false, "csp":{"connectDomains":[],"resourceDomains":[]}}}
    }]})
}
