//! Local stdio tools. Keep this explicit allowlist separate from the CLI.
//! In particular, "pair" returns a secret and must never become an MCP tool.
use super::{
    Cloud,
    command::{Command, Invitation},
    manage,
};
use clap::Subcommand;
use serde_json::{Value, json};
use suprowire::{Error, Result};

const TOOLS: &[&str] = &[
    "authorize",
    "authorization",
    "devices",
    "revoke_device",
    "login",
    "status",
    "logout",
    "overview",
    "org",
    "members",
    "workspaces",
    "agents",
    "usage",
    "activity",
    "billing",
    "permissions",
    "account",
    "invitations",
    "settings",
    "create",
    "access",
    "invite",
    "resend",
    "revoke",
    "visibility",
    "connect",
    "archive",
    "remove",
    "disconnect",
    "reset",
    "workspace_permission",
    "sender_permission",
    "handle",
    "account_name",
    "org_create",
    "checkout",
    "manage",
];

fn schema(op: &str, field: &str) -> Value {
    match field {
        "workspaces" => {
            json!({"type":"array","items":{"type":"string"},"minItems":1,"maxItems":64,"uniqueItems":true})
        }
        "scope"
            if matches!(
                op,
                "authorize" | "authorization" | "devices" | "revoke_device"
            ) =>
        {
            json!({"type":"string","enum":["send","manage","addresses"]})
        }
        "seats" => json!({"type":"integer","minimum":1,"maximum":1000}),
        "id" if op == "visibility" => json!({"type":"integer","minimum":1}),
        "visible" | "enabled" => json!({"type":"boolean"}),
        "interval" => json!({"type":"string","enum":["month","year"]}),
        "lang" => json!({"type":"string","enum":["en","cs","de"]}),
        "request_id" => json!({"type":"string","pattern":"^[a-f0-9]{32}$"}),
        _ => json!({"type":"string"}),
    }
}

pub fn tools() -> Vec<Value> {
    // Reuse CLI descriptions and required arguments. Validation after
    // deserialization is identical for both entry points.
    let commands = Command::augment_subcommands(clap::Command::new("cloud"));
    TOOLS.iter().map(|op| tool(&commands, op)).collect()
}

fn tool(commands: &clap::Command, op: &str) -> Value {
    let parent = match op {
        "resend" | "revoke" => commands
            .find_subcommand("invitations")
            .expect("invitations"),
        _ => commands,
    };
    let command = parent
        .find_subcommand(op.replace('_', "-"))
        .expect("Cloud command");
    let mut properties = json!({});
    if !matches!(op, "login" | "status" | "logout") {
        properties["org_id"] = json!({"type":"string","pattern":"^[a-f0-9]{32}$",
            "description":"Authorized organization ID from suprowire_cloud_status. Required if more than one organization is available."});
    }
    let mut required = vec![];
    for arg in command.get_arguments() {
        let field = arg.get_id().as_str();
        let mut spec = schema(op, field);
        if let Some(help) = arg.get_help() {
            spec["description"] = json!(help.to_string());
        }
        properties[field] = spec;
        if arg.is_required_set() {
            required.push(field);
        }
    }
    let read = matches!(
        op,
        "status"
            | "authorization"
            | "devices"
            | "overview"
            | "org"
            | "members"
            | "workspaces"
            | "agents"
            | "usage"
            | "activity"
            | "billing"
            | "permissions"
            | "account"
            | "invitations"
            | "connect"
    );
    json!({"name":format!("suprowire_cloud_{op}"),
        "description":command.get_about().expect("Cloud help").to_string(),
        "inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false},
        "annotations":{"readOnlyHint":read,"destructiveHint":!read,"openWorldHint":true}})
}

pub async fn call(op: &str, mut args: Value, dev_server: Option<String>) -> Result<Value> {
    let bad = || Error::invalid("Cloud arguments");
    if !TOOLS.contains(&op) {
        return Err(bad());
    }
    let fields = args.as_object_mut().ok_or_else(bad)?;
    // Reject null even for optional flags. A null workspace on remove
    // must not silently widen access removal to the whole organization.
    if fields.values().any(Value::is_null) {
        return Err(bad());
    }
    let org = fields
        .remove("org_id")
        .map(|v| v.as_str().map(str::to_owned).ok_or_else(bad))
        .transpose()?;
    fields.insert("op".into(), json!(op));
    let command = if matches!(op, "resend" | "revoke") {
        let sub: Invitation = serde_json::from_value(args).map_err(|_| bad())?;
        Command::Invitations { command: Some(sub) }
    } else {
        serde_json::from_value(args).map_err(|_| bad())?
    };
    manage(Cloud {
        org,
        command,
        dev_server,
    })
    .await
}
