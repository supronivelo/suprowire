//! Create a reply route for an explicit send. No host session, inbox or
//! delegated management key is assigned to the project sender.
use super::{
    Binding, Host, allocate, bad_response, db, path_str, positive_id, profile, project, work,
    wrong_identity,
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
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

// This is only a naming hint for a newly allocated private sender. Never
// select a main pairing or open a profile on the strength of a gitfile.
fn linked_checkout(root: &Path) -> Option<PathBuf> {
    fn line(path: &Path) -> Option<String> {
        let meta = path.symlink_metadata().ok()?;
        if !meta.is_file() || meta.len() > 8192 {
            return None;
        }
        let text = std::fs::read_to_string(path).ok()?;
        (text.lines().count() == 1).then(|| text.trim_end().to_owned())
    }
    let file = root.join(".git");
    let path = line(&file)?;
    let dir = root
        .join(path.strip_prefix("gitdir: ")?)
        .canonicalize()
        .ok()?;
    let entries = dir.parent()?;
    let common = entries.parent()?;
    if entries.file_name()? != "worktrees"
        || common.file_name()? != ".git"
        || !common.join("HEAD").is_file()
        || dir
            .join(line(&dir.join("commondir"))?)
            .canonicalize()
            .ok()?
            != common
        || dir.join(line(&dir.join("gitdir"))?).canonicalize().ok()? != file
    {
        return None;
    }
    Some(common.parent()?.to_owned())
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
            self.check(&client.url, &info)?;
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
                "No matching sender in this checkout or directory. This device has no owner profile \
                 for this namespace to create a private sender.",
            ));
        };
        let owner = profile::load(Path::new(path))?;
        let me = owner.call("me", json!({})).await?;
        self.check(&owner.url, &me)?;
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

        let checkout = linked_checkout(Path::new(root));
        let suffix = fingerprint(&json!([
            self.device,
            checkout.as_deref().and_then(Path::to_str).unwrap_or(root),
            self.namespace,
            host.key(),
            "work"
        ]));
        let name = format!("{}-{}", host.key(), &suffix[..10]);
        let path = allocate(host, root, Some(&self.namespace), Some(&name), false).await?;
        let client = profile::load(Path::new(&path))?;
        let info = client.call("suprowire_identity", json!({})).await?;
        self.check(&client.url, &info)?;
        if info["visibility"] != "private" {
            return Err(wrong_identity());
        }
        Ok((path, fingerprint(&json!(client.token)), info))
    }
}

fn account(conn: &Connection, host: Host, to: &str, root: &str) -> Result<Account> {
    let namespace = Address::parse(to).map(|a| a.namespace);
    // Upgraded databases can still have owner, codex and claude in setup.
    // Only the device identifier comes from that table.
    let account = conn
        .query_row(
            "SELECT a.namespace,a.namespace_id,a.origin,a.username,a.owner,
                    CASE ?1 WHEN 'codex' THEN a.codex ELSE a.claude END,s.device
             FROM accounts a CROSS JOIN setup s
             WHERE a.namespace=?2 OR (?2 IS NULL AND a.preferred=1)",
            params![host.key(), namespace],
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
        .optional()?
        .ok_or_else(|| {
            work::missing_sender(if namespace.is_some() {
                "No matching sender in this checkout or directory and no account configured for \
                 this namespace on this device."
            } else {
                "No matching sender in this checkout or directory and no preferred account on \
                 this device. Check the full owner/namespace/agent address."
            })
        })?;
    if let Some((address, state)) = conn
        .query_row(
            "SELECT agent,state FROM bindings WHERE project=? AND host=? AND namespace=?
            AND state IN ('off','disabled') ORDER BY agent LIMIT 1",
            params![root, host.key(), account.namespace],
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

pub(super) async fn sender(host: Host, to: &str) -> Result<Binding> {
    // Only first sends compete during network I/O. Connecting and disconnecting
    // must not wait for an unrelated directory or registration request.
    let _provision = super::change_lock("automatic.lock").await?;
    let mut conn = db()?;
    match work::project_sender(&conn, host, None, Some(to)) {
        Err(e) if e.code == "no_project_sender" => {}
        other => return other,
    }
    let project = project()?;
    let root = path_str(&project)?;
    let selected = account(&conn, host, to, root)?;
    let (path, credential, info) = selected.sender(host, root, to).await?;
    let agent = info["agent"].as_str().ok_or_else(bad_response)?;
    let namespace_id = positive_id(&info, "namespace_id")?;
    let agent_id = positive_id(&info, "agent_id")?;
    let visibility = info["visibility"].as_str().ok_or_else(bad_response)?;

    // Recheck local authorization under the pairing lock after the network
    // calls. A simultaneous disconnect, recovery or account change wins.
    let _guard = super::pairing_lock().await?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if account(&tx, host, to, root)? != selected {
        return Err(unavailable());
    }
    let generation = Uuid::new_v4().to_string();
    let added = tx.execute(
        "INSERT INTO bindings(project,host,profile,origin,namespace,agent,generation,credential,state,namespace_id,agent_id,visibility)
         VALUES(?,?,?,?,?,?,?,?,'waiting',?,?,?) ON CONFLICT(origin,agent) DO NOTHING",
        params![
            root, host.key(), path, selected.origin, selected.namespace, agent, generation,
            credential, namespace_id, agent_id, visibility
        ],
    )?;
    let generation = if added == 1 {
        tx.execute("INSERT INTO work_senders VALUES(?)", [&generation])?;
        generation
    } else {
        // A linked worktree may reuse only the exact automatically generated
        // private credential. Configured profiles and main pairings stay local.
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
