//! Local chat identifiers stay on the device. Owner accounts can list their
//! remote receivers in detail. Activity sharing is optional per receiving chat.
use crate::{pairing, profile};
use futures_util::future::join_all;
use serde_json::{Value, json};
use std::time::Duration;
use suprowire::{Address, Error, Result, canonical_id};
use tokio::time::{Instant, sleep, timeout};

fn connected(state: &Value) -> bool {
    matches!(state.as_str(), Some("online" | "replies_only"))
}

fn present(mut row: Value) -> Value {
    let fields = row.as_object_mut().unwrap();
    fields.remove("agent_id");
    fields.remove("server");
    fields.remove("same_project");
    if fields.get("namespace").and_then(Value::as_str) == Some(suprowire::DEFAULT_NAMESPACE) {
        fields.remove("namespace");
    }
    if let Some(Value::String(id)) = fields.remove("session")
        && fields["client"] == "codex"
        && canonical_id(&id)
    {
        fields.insert("thread".into(), json!(format!("codex://threads/{id}")));
    }
    if !connected(&fields["state"]) || !fields.contains_key("route") {
        fields.insert("route".into(), json!("unverified"));
    }
    if fields.get("current").and_then(Value::as_bool) == Some(true)
        && let Some(hint) = remedy(&row)
    {
        row["next_step"] = json!(hint);
    }
    row
}

pub async fn confirmation(paired: Value) -> Result<Value> {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let local = pairing::status()?;
        let here = local["bindings"]
            .as_array()
            .and_then(|b| {
                b.iter().find(|r| {
                    ["server", "client", "session", "namespace", "agent"]
                        .iter()
                        .all(|field| r[*field] == paired[*field])
                })
            })
            .ok_or_else(|| Error::local("not_paired", "The chat pairing changed during setup."))?;
        if Instant::now() >= deadline
            || !(matches!(
                here["state"].as_str(),
                Some("waiting" | "connecting" | "reconnecting")
            ) || (here["state"] == "online" && here["route"] == "desktop_waiting"))
        {
            let mut result = present(here.clone());
            if let Some(admin) = paired.get("server_admin") {
                result["server_admin"] = admin.clone();
            }
            if let Some(access) = paired.get("address_profile") {
                result["address_profile"] = access.clone();
            }
            if result["visibility"] == "namespace"
                && let Some(notice) = paired.get("visibility_notice")
            {
                result["visibility_notice"] = notice.clone();
            }
            return Ok(result);
        }
        sleep(Duration::from_millis(100)).await;
    }
}

fn remedy(row: &Value) -> Option<&'static str> {
    if matches!(row["state"].as_str(), Some("online" | "waiting")) {
        match row["background"]["state"].as_str() {
            Some("needs_monitor") => {
                return Some(
                    "Claude CLI background delivery is waiting for the original terminal. Reopen that session with its usual profile and reload the plugin.",
                );
            }
            Some("rate_limited") => {
                return Some(
                    "The background limit is six turns in ten minutes. Wait for a slot or open the original terminal.",
                );
            }
            Some("session_active") => {
                return Some(
                    "Claude reports this session is already running. Reload its plugin to receive messages here.",
                );
            }
            Some(_) if row["background"]["service_running"] == false => {
                return Some(
                    "The login service is unavailable. Keep this Claude CLI session open or reinstall the SuproWire service.",
                );
            }
            _ => {}
        }
    }
    match (
        row["state"].as_str()?,
        row["route"].as_str(),
        row["client"].as_str()?,
    ) {
        ("uncertain", _, _) => {
            Some("Check the selected chat for the previous notice before resolving delivery.")
        }
        ("disabled", _, _) => Some("This address is disabled. Check access with its owner."),
        ("paused", _, _) => Some("Wait for the deadline or resume this chat."),
        ("online", Some("queue_ready" | "desktop_ready"), _) => None,
        ("online", Some("monitor_unverified"), _) => Some(
            "The terminal monitor cannot confirm chat handoff. The login service resumes the paired Claude CLI session automatically and uses model allowance even with the terminal closed.",
        ),
        ("online", Some("desktop_blocked"), _) => {
            Some("Claude declined the prompt. Resume this Code session or reload the plugin.")
        }
        ("online" | "waiting", _, "claude") => {
            Some("Reload plugins or reopen this same Claude Code session.")
        }
        ("online" | "waiting" | "missing_codex" | "codex_unavailable", _, "codex") => Some(
            "Check the local Codex installation and reopen the selected chat to verify its queue.",
        ),
        ("connecting" | "reconnecting", _, _) => {
            Some("Check server connectivity and recheck status.")
        }
        _ => None,
    }
}

async fn directory(account: &Value) -> Result<Value> {
    let ns = account["namespace"]
        .as_str()
        .ok_or_else(|| Error::invalid("namespace"))?;
    let owner = profile::load(&pairing::owner_path_for(
        Some(ns),
        account["server"].as_str(),
    )?)?;
    if owner.identity() != account["server"] {
        return Err(Error::invalid("server"));
    }
    owner.call("agents", json!({})).await
}

/// Internal joins use the stable pin. Show the effective destination only at
/// the CLI boundary, after computing receiver state from the original ledger.
pub fn diagnostic() -> Result<Value> {
    let mut result = pairing::status()?;
    for group in ["accounts", "bindings"] {
        for row in result[group].as_array_mut().unwrap() {
            if let Some(url) = row["server"].as_str() {
                row["server"] = json!(crate::cutover::endpoint(url));
            }
        }
    }
    Ok(result)
}

pub async fn overview() -> Result<Value> {
    // A failed refresh must not hide a different server's working receivers.
    let budget = Duration::from_secs(4);
    let _ = timeout(budget, pairing::sync(None)).await;
    let local = pairing::status()?;
    let mut rows = local["bindings"].as_array().unwrap().clone();
    let accounts: Vec<_> = local["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|account| account["has_owner_profile"] == true)
        .collect();
    let directories = join_all(
        accounts
            .iter()
            .map(|account| timeout(budget, directory(account))),
    )
    .await;
    let mut unavailable = 0;
    for (account, response) in accounts.iter().zip(directories) {
        let listing = response.ok().and_then(Result::ok);
        let Some(agents) = listing.as_ref().and_then(|v| v["agents"].as_array()) else {
            unavailable += 1;
            for row in &mut rows {
                if row["server"] == account["server"]
                    && row["namespace"] == account["namespace"]
                    && connected(&row["state"])
                {
                    row["state"] = json!("unknown");
                }
            }
            continue;
        };
        for agent in agents {
            let Some(address) = agent["agent"].as_str().and_then(Address::parse) else {
                continue;
            };
            if account["owner"] != address.owner || account["namespace"] != address.namespace {
                continue;
            }
            let state = agent["state"]
                .as_str()
                .filter(|s| matches!(*s, "online" | "offline" | "registered" | "disabled"))
                .unwrap_or("unknown");
            let client = agent["client"]
                .as_str()
                .filter(|s| matches!(*s, "codex" | "claude"))
                .unwrap_or("unknown");
            let Some(visibility) = agent["visibility"]
                .as_str()
                .filter(|v| matches!(*v, "private" | "namespace"))
            else {
                continue;
            };
            if let Some(row) = rows.iter_mut().find(|r| {
                r["server"] == account["server"]
                    && r["agent"] == agent["agent"]
                    && r["agent_id"] == agent["agent_id"]
            }) {
                row["visibility"] = json!(visibility);
                if let Some(creation) = profile::creation_type(agent) {
                    row["creation_type"] = json!(creation);
                }
                if row["state"] == "paused" {
                    if state == "disabled" {
                        row["state"] = json!("disabled");
                        row.as_object_mut().unwrap().remove("paused_until");
                    }
                    continue;
                }
                if state == "online" && !connected(&row["state"]) && row["replies_only"] != true {
                    // A stored local assignment does not identify a live socket elsewhere.
                    row["state"] = json!(state);
                    row["client"] = json!(client);
                    let fields = row.as_object_mut().unwrap();
                    for key in [
                        "session",
                        "project",
                        "current",
                        "previews",
                        "background",
                        "activity_sharing",
                        "activity_notice",
                    ] {
                        fields.remove(key);
                    }
                    crate::activity::copy_remote(row, agent);
                } else if connected(&row["state"]) && state != "online" {
                    row["state"] = json!("unknown");
                }
            } else {
                let mut row = json!({"server":account["server"],"agent":agent["agent"],"namespace":address.namespace,
                    "client":client,"state":state,"visibility":visibility});
                if let Some(creation) = profile::creation_type(agent) {
                    row["creation_type"] = json!(creation);
                }
                crate::activity::copy_remote(&mut row, agent);
                rows.push(row);
            }
        }
    }
    // Keep the normal display compact. Expose an endpoint only where
    // the same namespace is present on more than one organization.
    let mut origins = std::collections::BTreeMap::<_, std::collections::BTreeSet<_>>::new();
    for row in rows.iter().chain(local["accounts"].as_array().unwrap()) {
        origins
            .entry(row["namespace"].as_str().unwrap())
            .or_default()
            .insert(row["server"].as_str().unwrap());
    }
    let visible = rows
        .iter()
        .map(|r| {
            let mut item = present(r.clone());
            if origins[r["namespace"].as_str().unwrap()].len() > 1 {
                item["server"] = json!(crate::cutover::endpoint(r["server"].as_str().unwrap()));
            }
            item
        })
        .collect::<Vec<_>>();
    let mut result = json!({"bindings":visible});
    #[cfg(unix)]
    if let Some(update) = crate::updates::notice() {
        result["update"] = update;
    }
    if unavailable > 0 {
        result["unavailable_accounts"] = json!(unavailable);
    }
    Ok(result)
}
