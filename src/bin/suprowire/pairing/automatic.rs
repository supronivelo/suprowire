//! Create a local reply route for an unpaired project. Cloud messages between
//! workspaces use the main source directly. No host session, inbox or
//! delegated management key is assigned to the project sender.
use super::{
    Binding, Host, allocate, bad_response, db, path_str, positive_id, profile, project, projects,
    work, wrong_identity,
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};
use std::path::Path;
use suprowire::{Address, Error, Result, fingerprint};
use uuid::Uuid;

fn unavailable() -> Error {
    Error::local(
        "no_project_sender",
        "No authorized sender for this recipient in this project.",
    )
}

fn matches_contact(address: &str, to: &str) -> bool {
    Address::parse(address).is_some_and(|a| {
        address == to || a.agent == to || to.split_once(':') == Some((a.owner, a.agent))
    })
}

// Legacy cross-workspace profiles remain valid for replies and pinned retries only.
pub(super) fn source_workspace(binding: &Binding) -> Result<Option<&str>> {
    let dir = crate::receiver::state_dir(None)?.join("work-profiles");
    let Ok(relative) = binding.profile.strip_prefix(dir) else {
        return Ok(None);
    };
    Ok(relative
        .parent()
        .and_then(Path::to_str)
        .filter(|s| suprowire::name(s)))
}

#[derive(PartialEq)]
struct Account {
    namespace: String,
    id: Option<i64>,
    origin: String,
    username: String,
    owner: Option<String>,
    first: Option<String>,
    device: String,
}

impl Account {
    fn check(&self, url: &str, info: &Value) -> Result<()> {
        if self.origin != url
            || info["namespace"] != self.namespace
            || self.id.is_some_and(|id| info["namespace_id"] != id)
            || !(info["owner"] == self.username
                || info["agent"]
                    .as_str()
                    .and_then(Address::parse)
                    .is_some_and(|a| a.owner == self.username && a.namespace == self.namespace))
        {
            return Err(wrong_identity());
        }
        Ok(())
    }

    async fn sender(&self, host: Host, root: &str, to: &str) -> Result<(String, String, Value)> {
        // An explicitly configured, unused profile can already be shared
        // with a teammate. Never change its visibility or take a paired key.
        if let Some(path) = &self.first
            && !db()?
                .prepare("SELECT 1 FROM bindings WHERE profile=?")?
                .exists([path])?
        {
            let client = profile::load(Path::new(path))?;
            let info = client.call("suprowire_identity", json!({})).await?;
            self.check(client.identity(), &info)?;
            if info["contacts"]
                .as_array()
                .ok_or_else(bad_response)?
                .iter()
                .any(|c| c["agent"].as_str().is_some_and(|a| matches_contact(a, to)))
            {
                return Ok((path.clone(), fingerprint(&json!(client.token)), info));
            }
            if self.owner.is_none() {
                return Err(work::missing_sender(
                    "No match in the configured sender's contacts. Check the recipient address \
                     and visibility. This device has no owner profile for this namespace.",
                ));
            }
        }

        // A private sender can reach only this owner's active addresses.
        // Check before registration so typos and inaccessible contacts cost no slots.
        let Some(path) = &self.owner else {
            return Err(work::missing_sender(
                "No matching sender in this repository or directory. This device has no owner profile \
                 for this namespace to create a private sender.",
            ));
        };
        let owner = profile::load(Path::new(path))?;
        let me = owner.call("me", json!({})).await?;
        self.check(owner.identity(), &me)?;
        let directory = owner.call("agents", json!({})).await?;
        if !directory["agents"]
            .as_array()
            .ok_or_else(bad_response)?
            .iter()
            .any(|a| {
                a["active"] == true && a["agent"].as_str().is_some_and(|s| matches_contact(s, to))
            })
        {
            return Err(Error::local(
                "invalid_recipient",
                "No available contact matches this address.",
            ));
        }

        let checkout = projects::main_checkout(Path::new(root));
        let suffix = fingerprint(&json!([
            self.device,
            checkout.as_deref().and_then(Path::to_str).unwrap_or(root),
            self.namespace,
            host.key(),
            "work"
        ]));
        let name = format!("{}-{}", host.key(), &suffix[..10]);
        let allocation = allocate(
            host,
            root,
            Some(&self.namespace),
            &self.origin,
            super::Registration::Automatic(&name),
            Some("private"),
        )
        .await?;
        let path = allocation.path;
        let client = profile::load(Path::new(&path))?;
        let info = client.call("suprowire_identity", json!({})).await?;
        self.check(client.identity(), &info)?;
        if info["visibility"] != "private" {
            return Err(wrong_identity());
        }
        Ok((path, fingerprint(&json!(client.token)), info))
    }
}

fn account(
    conn: &Connection,
    host: Host,
    to: &str,
    root: &str,
    origin: Option<&str>,
) -> Result<Account> {
    let namespace = Address::parse(to).map(|a| a.namespace);
    let resolved = match (namespace, origin) {
        (Some(ns), None) => super::unique_origin(conn, ns)?,
        _ => None,
    };
    // Upgraded databases can still have owner, codex and claude in setup.
    // Only the device identifier comes from that table.
    let account = conn
        .query_row(
            "SELECT a.namespace,a.namespace_id,a.origin,a.username,a.owner,
                    CASE ?1 WHEN 'codex' THEN a.codex ELSE a.claude END,s.device
             FROM accounts a CROSS JOIN setup s
             WHERE (a.namespace=?2 OR (?2 IS NULL AND a.preferred=1))
             AND ((?2 IS NULL AND ?3 IS NULL) OR a.origin=?3)",
            params![host.key(), namespace, origin.or(resolved.as_deref())],
            |r| {
                Ok(Account {
                    namespace: r.get(0)?,
                    id: r.get(1)?,
                    origin: r.get(2)?,
                    username: r.get(3)?,
                    owner: r.get(4)?,
                    first: r.get(5)?,
                    device: r.get(6)?,
                })
            },
        )
        .optional()?;
    let account = account.ok_or_else(|| {
        work::missing_sender(if namespace.is_some() {
            "No matching sender in this repository or directory and no account configured for \
                 this namespace on this device."
        } else {
            "No matching sender in this repository or directory and no preferred account on \
                 this device. Check the full owner/namespace/agent address."
        })
    })?;
    if let Some((address, state)) = conn
        .query_row(
            "SELECT agent,state FROM bindings WHERE generation IN (SELECT value FROM json_each(?)) AND host=? AND namespace=? AND origin=?
            AND state IN ('off','disabled') ORDER BY agent LIMIT 1",
            params![projects::Scope::at(conn, Path::new(root))?.generations(), host.key(), account.namespace,account.origin],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
    {
        let hint = if state == "disabled" {
            "is disabled. Ask the owner to restore access before sending."
        } else {
            "was disconnected. Explicitly reconnect it in the intended chat to use it again."
        };
        return Err(Error::local(
            "no_project_sender",
            format!("{address} {hint}"),
        ));
    }
    Ok(account)
}

pub(super) async fn sender(
    host: Host,
    to: &str,
    origin: Option<&str>,
    root: Option<&Path>,
) -> Result<Binding> {
    // Only first sends compete during network I/O. Connecting and disconnecting
    // must not wait for an unrelated directory or registration request.
    let _provision = super::change_lock("automatic.lock").await?;
    let mut conn = db()?;
    match work::project_sender(&conn, host, None, Some(to), origin, root) {
        Err(e) if e.code == "no_project_sender" => {}
        other => return other,
    }
    let project = match root {
        Some(path) => path.to_owned(),
        None => project()?,
    };
    let root = path_str(&project)?;
    let selected = account(&conn, host, to, root, origin)?;
    let (path, credential, info) = selected.sender(host, root, to).await?;
    let agent = info["agent"].as_str().ok_or_else(bad_response)?;
    let namespace_id = positive_id(&info, "namespace_id")?;
    let agent_id = positive_id(&info, "agent_id")?;
    let visibility = info["visibility"].as_str().ok_or_else(bad_response)?;

    // Recheck local authorization under the pairing lock after the network
    // calls. A simultaneous disconnect, recovery or account change wins.
    let _guard = super::pairing_lock().await?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if account(&tx, host, to, root, origin)? != selected {
        return Err(unavailable());
    }
    let generation = Uuid::new_v4().to_string();
    let added = tx.execute(
        "INSERT INTO bindings(project,host,profile,origin,namespace,agent,generation,credential,state,namespace_id,agent_id,visibility,creation_type)
         VALUES(?,?,?,?,?,?,?,?,'waiting',?,?,?,?) ON CONFLICT(origin,agent) DO NOTHING",
        params![
            root, host.key(), path, selected.origin, selected.namespace, agent, generation,
            credential, namespace_id, agent_id, visibility, profile::creation_type(&info)
        ],
    )?;
    let generation = if added == 1 {
        tx.execute("INSERT INTO work_senders VALUES(?)", [&generation])?;
        generation
    } else {
        // An allocation collision can reuse only this exact private credential.
        // Borrowing a connected sender never changes its pairing.
        if visibility != "private"
            || selected.first.as_ref() == Some(&path)
            || selected.owner.is_none()
        {
            return Err(unavailable());
        }
        let existing: String = tx.query_row(
            "SELECT generation FROM bindings JOIN work_senders USING(generation)
             WHERE origin=? AND agent=? AND host=? AND profile=? AND credential=?
             AND namespace_id=? AND agent_id=? AND visibility='private' AND state NOT IN ('off','disabled')
             AND session IS NULL",
            params![selected.origin, agent, host.key(), path, credential, namespace_id, agent_id],
            |r| r.get(0),
        ).optional()?.ok_or_else(unavailable)?;
        tx.execute(
            "INSERT OR IGNORE INTO work_projects(generation,project) VALUES(?,?)",
            params![existing, root],
        )?;
        existing
    };
    tx.commit()?;
    work::by_generation(&conn, &generation)
}
