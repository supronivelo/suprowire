//! Return only the documented fields. In particular, never put a credential,
//! a raw server error, a teammate link or an arbitrary redirect into a chat.
use super::{
    Session,
    command::{Command, Kind, Request, hex},
};
use crate::{client::bad_response, workspace};
use serde_json::{Value, json};
use suprowire::{Error, Result, name};

fn fields(v: &Value, keys: &[&str]) -> Result<Value> {
    let source = v.as_object().ok_or_else(bad_response)?;
    let mut result = json!({});
    for &k in keys {
        if let Some(value) = source.get(k) {
            if value.is_object()
                || (value.is_array()
                    && (k != "workspaces"
                        || !value
                            .as_array()
                            .unwrap()
                            .iter()
                            .all(|w| w.as_str().is_some_and(name))))
            {
                return Err(bad_response());
            }
            result[k] = value.clone();
        }
    }
    // Keep provider diagnostics private. This one public reason applies
    // only to a failed delivery, both on receipts and in the pending list.
    if result["delivery"] == "failed" && v["delivery_error"] == "email_capacity" {
        result["delivery_error"] = json!("email_capacity");
    }
    Ok(result)
}

fn list(v: &Value, keys: &[&str]) -> Result<Value> {
    v.as_array()
        .ok_or_else(bad_response)?
        .iter()
        .map(|item| fields(item, keys))
        .collect::<Result<Vec<_>>>()
        .map(Value::Array)
}

fn read(action: &str, org_id: &str, v: &Value) -> Result<Value> {
    const USAGE: &[&str] = &[
        "messageLimit",
        "addressLimit",
        "retentionDays",
        "fileLimit",
        "storageLimit",
        "month",
        "resetsAt",
        "messages",
        "addresses",
        "storageBytes",
    ];
    const LIMITS: &[&str] = &[
        "members",
        "workspaces",
        "messages",
        "addresses",
        "storageBytes",
        "teamStorageGB",
        "historyDays",
    ];
    const BILLING: &[&str] = &[
        "seats",
        "paidSeats",
        "grantedSeats",
        "complimentarySeats",
        "complimentaryExpiresAt",
        "status",
        "subscribed",
        "trialEnds",
        "trialGraceEnd",
        "unitAmount",
        "interval",
        "billingSuspended",
        "paymentRequired",
        "trialAvailable",
        "historyGraceEnd",
        "readOnly",
    ];
    Ok(match action {
        "org" | "overview" => {
            let org = fields(&v["org"], &["id", "name", "description", "role", "plan"])?;
            if org["id"] != org_id {
                return Err(bad_response());
            }
            if action == "org" {
                json!({"org":org})
            } else {
                let mut summary = fields(v, &["members", "workspaces", "agents", "online"])?;
                summary["org"] = org;
                summary["usage"] = fields(&v["usage"], USAGE)?;
                summary["limits"] = fields(&v["limits"], LIMITS)?;
                summary
            }
        }
        "members" => {
            json!({"members":list(&v["members"],&["id","name","email","handle","mailboxHandle","role","workspaces"])?})
        }
        "workspaces" => json!({"workspaces":list(&v["workspaces"],&["name","namespace"])?}),
        "agents" => {
            json!({"agents":list(&v["agents"],&["address","workspace","mine","id","creation_type","visible","active","online","receiverVersion"])?})
        }
        "activity" => json!({"activity":list(&v["activity"],&["at","actor","action","detail"])?}),
        "invitations" => {
            json!({"invitations":list(&v["invitations"],&["id","email","workspace","workspaces","expiresAt","delivery"])?})
        }
        "usage" => {
            json!({"usage":fields(&v["usage"],USAGE)?,"limits":fields(&v["limits"],LIMITS)?})
        }
        "billing" => {
            json!({"plan":v["plan"].as_str().ok_or_else(bad_response)?,"billing":fields(&v["billing"],BILLING)?,"limits":fields(&v["limits"],LIMITS)?})
        }
        "permissions" => json!({
            "workspacePermissions":list(&v["workspacePermissions"],&["workspace","scope","enabled"])?,
            "senderPermissions":list(&v["senderPermissions"],&["workspace","enabled"])?}),
        "account" => {
            json!({"account":fields(&v["account"],&["name","email","handle","mailboxHandle","id"])?})
        }
        _ => return Err(bad_response()),
    })
}

fn receipt(request: &Request, v: &Value) -> Result<Value> {
    let valid = match v["membership"].as_str() {
        Some("pending") => v["invitation_id"].as_str().is_some_and(hex) && v["expires_at"].is_i64(),
        Some("member") => v["invitation_id"].is_null() && v["expires_at"].is_null(),
        _ => false,
    };
    if !valid
        || !matches!(
            v["delivery"].as_str(),
            Some("sent" | "queued" | "failed" | "unchanged")
        )
    {
        return Err(bad_response());
    }
    let mut result = fields(
        v,
        &["invitation_id", "membership", "delivery", "expires_at"],
    )?;
    for key in ["pending", "granted", "unchanged"] {
        let names = v[key].as_array().ok_or_else(bad_response)?;
        if !names.iter().all(|s| s.as_str().is_some_and(name)) {
            return Err(bad_response());
        }
        result[key] = v[key].clone();
    }
    result["request_id"] = request.data["request_id"].clone();
    if let Some(email) = request.data.get("email") {
        result["email"] = email.clone();
    }
    Ok(result)
}

pub(super) fn verified(
    command: &Command,
    request: &Request,
    session: &Session,
    org: &str,
    v: Value,
) -> Result<Value> {
    if v.to_string().contains(&session.device) {
        return Err(bad_response());
    }
    match request.kind {
        Kind::Read => read(request.action, org, &v),
        Kind::Write if v["ok"] == true => Ok(json!({"ok":true})),
        Kind::Email => receipt(request, &v),
        Kind::Confirm if v["confirmation_required"] == true => {
            let path = v["path"].as_str().ok_or_else(bad_response)?;
            let prefix = format!("/cloud?team={org}&confirm=");
            if !path.strip_prefix(&prefix).is_some_and(hex) {
                return Err(bad_response());
            }
            Ok(json!({"confirmation_required":true,"url":format!("{}{path}",session.origin)}))
        }
        Kind::Pair => {
            let Command::Pair {
                address, private, ..
            } = command
            else {
                return Err(bad_response());
            };
            workspace::pair_response(
                &v,
                address,
                *private,
                &format!("{}/t/{org}", session.origin),
                &session.device,
            )
        }
        _ => Err(bad_response()),
    }
}

pub(super) fn uncertain(request: &Request, mut e: Error) -> Error {
    if e.status >= 500
        || e.status == 408
        || (e.status == 0 && matches!(e.code.as_str(), "network_error" | "bad_response"))
    {
        match request.kind {
            Kind::Email=>e.message.push_str(&format!(
                " Delivery is uncertain. Check Cloud invitations. For an identical retry use request_id {}.",
                request.data["request_id"].as_str().expect("email key"))),
            Kind::Write=>e.message.push_str(" The change may have succeeded. Check Cloud before retrying."),
            Kind::Pair=>e.message.push_str(" A pairing prompt may have been issued. Unused links expire in ten minutes."),
            _=>{}
        }
    }
    e
}

pub(super) fn explain(mut e: Error) -> Error {
    let advice = match e.code.as_str() {
        "unauthorized" | "device_expired" => {
            "Sign in again with 'suprowire cloud login' or suprowire_cloud_login."
        }
        "forbidden" => "Check organization membership and your role.",
        "device_pending" | "device_exists" => {
            "If you lost the code or need to change organizations or access, run 'suprowire cloud logout', then 'suprowire cloud login'. Select the organizations and choose Manage for changes."
        }
        "unknown_organization" | "no_organization" | "manage_required" => {
            "To change organizations or access, run 'suprowire cloud logout', then 'suprowire cloud login'. Select the organizations and choose Manage for changes."
        }
        "email_not_allowed" => {
            "Cloud access is restricted. The recipient's email address must be allowed before you can invite them."
        }
        "rate_limited" | "invite_limit" => "Wait before submitting another request.",
        "pending_limit" => "Revoke unused pending invitations before sending more.",
        "seat_limit" => "All organization seats are in use.",
        "seat_change_pending" => "Wait for the pending seat order to complete or expire.",
        "invitation_conflict" => "Check the pending invitation before changing its workspaces.",
        "request_conflict" => "Use the original request ID only for the identical invitation.",
        "invite_expired" => {
            "Check the pending invitations. This one expired or is no longer available."
        }
        "workspace_exists" => "This workspace name is reserved. Check the workspace list.",
        "workspace_limit" => "This organization has reached its workspace limit.",
        "read_only" => "This organization is currently read-only.",
        "already_paired" => {
            "This account is already enrolled. Its addresses and keys are unchanged."
        }
        "pairing_pending" => "A pairing link is still valid. Use it or wait for it to expire.",
        "agent_changed" | "address_mismatch" => {
            "Check the owner, namespace and exact agent address."
        }
        _ => return e,
    };
    e.message.push(' ');
    e.message.push_str(advice);
    e
}
