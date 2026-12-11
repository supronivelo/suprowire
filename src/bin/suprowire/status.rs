//! Local chat identifiers stay on the device. Only an owner account can
//! request the connection state of other receivers in its namespace.
use crate::{pairing, profile};
use futures_util::future::join_all;
use serde_json::{Value, json};
use std::time::Duration;
use suprowire::{Address, Error, Result, canonical_id};
use tokio::time::{Instant, sleep, timeout};

fn present(mut row: Value) -> Value {
    let fields = row.as_object_mut().unwrap();
    fields.remove("agent_id");
    fields.remove("server");
    if fields.get("namespace").and_then(Value::as_str) == Some(suprowire::DEFAULT_NAMESPACE) {
        fields.remove("namespace");
    }
    if let Some(Value::String(id)) = fields.remove("session")
        && fields["client"] == "codex"
        && canonical_id(&id)
    {
        fields.insert("thread".into(), json!(format!("codex://threads/{id}")));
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
            || !matches!(
                here["state"].as_str(),
                Some("waiting" | "connecting" | "reconnecting")
            )
        {
            let mut result = present(here.clone());
            if let Some(admin) = paired.get("server_admin") {
                result["server_admin"] = admin.clone();
            }
            return Ok(result);
        }
        sleep(Duration::from_millis(100)).await;
    }
}

async fn directory(account: &Value) -> Result<Value> {
    let ns = account["namespace"]
        .as_str()
        .ok_or_else(|| Error::invalid("namespace"))?;
    let owner = profile::load(&pairing::owner_path(Some(ns))?)?;
    if owner.url != account["server"] {
        return Err(Error::invalid("server"));
    }
    owner.call("agents", json!({})).await
}

pub async fn overview() -> Result<Value> {
    // A failed refresh must not hide a different server's working receivers.
    let budget = Duration::from_secs(4);
    let _ = timeout(budget, pairing::sync(None)).await;
    let local = pairing::status()?;
    let mut rows = local["bindings"].as_array().unwrap().clone();
    let accounts = local["accounts"].as_array().unwrap();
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
                    && row["state"] == "online"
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
                if state == "online" && row["state"] != "online" {
                    // A stored local assignment does not identify a live socket elsewhere.
                    row["state"] = json!(state);
                    row["client"] = json!(client);
                    let fields = row.as_object_mut().unwrap();
                    for key in ["session", "project", "current"] {
                        fields.remove(key);
                    }
                } else if row["state"] == "online" && state != "online" {
                    row["state"] = json!("unknown");
                }
            } else {
                rows.push(json!({"agent":agent["agent"],"namespace":address.namespace,
                    "client":client,"state":state,"visibility":visibility}));
            }
        }
    }
    let mut result = json!({"bindings":rows.into_iter().map(present).collect::<Vec<_>>()});
    #[cfg(unix)]
    if let Some(update) = crate::updates::notice() {
        result["update"] = update;
    }
    if unavailable > 0 {
        result["unavailable_accounts"] = json!(unavailable);
    }
    Ok(result)
}
