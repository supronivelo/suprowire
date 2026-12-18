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

pub(super) fn matches_contact(address: &str, to: &str) -> bool {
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

pub(super) fn returns_dir() -> Result<std::path::PathBuf> {
    // Binding profiles use canonical paths, including on systems where
    // a parent of the configured state directory is a symbolic link.
    Ok(crate::receiver::state_dir(None)?
        .canonicalize()?
        .join("project-returns"))
}

pub(super) fn return_parent(binding: &Binding) -> Result<Option<&str>> {
    if binding.profile.parent() != Some(returns_dir()?.as_path()) {
        return Ok(None);
    }
    Ok(Some(
        binding
            .profile
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| suprowire::canonical_id(s))
            .ok_or_else(wrong_identity)?,
    ))
}

// Only an actual, current pairing in this repository can be the destination.
// No account fallback, remote contact list or unverified gitfile is proof.
fn paired_target(
    conn: &Connection,
    root: &Path,
    to: &str,
    origin: Option<&str>,
) -> Result<Option<Binding>> {
    let scope = projects::Scope::at(conn, root)?;
    let mut selected = None;
    let mut q = conn.prepare(&format!(
        "{} WHERE session IS NOT NULL AND generation IN active_receivers
          AND generation IN (SELECT value FROM json_each(?1)) AND (?2 IS NULL OR origin=?2)",
        super::SELECT_ALL
    ))?;
    for row in q.query_map(params![scope.generations(), origin], Binding::row)? {
        let b = row?;
        if !matches_contact(&b.agent, to) {
            continue;
        }
        if selected.is_some() {
            return Err(Error::local(
                "ambiguous_recipient",
                "Select one paired address and server.",
            ));
        }
        selected = Some(b);
    }
    Ok(selected)
}

// A new contact may have acquired the same short name since the return
// address was created. Check the pairing's directory, not just its peer.
pub(super) async fn check_short_name(parent: &Binding, to: &str) -> Result<()> {
    if suprowire::name(to) {
        let agent = parent.client()?;
        let me = agent.call("suprowire_identity", json!({})).await?;
        if me["agent"] != parent.agent {
            return Err(wrong_identity());
        }
        if me["contacts"]
            .as_array()
            .ok_or_else(bad_response)?
            .iter()
            .any(|c| c["agent"].as_str().is_some_and(|s| matches_contact(s, to)))
        {
            return Err(Error::local(
                "ambiguous_recipient",
                "Use the full address of the intended chat.",
            ));
        }
    }
    Ok(())
}

async fn project_return(
    conn: &mut Connection,
    host: Host,
    project: &Path,
    parent: Binding,
    to: &str,
    origin: Option<&str>,
) -> Result<Binding> {
    let agent = parent.client()?;
    check_short_name(&parent, to).await?;
    let access = parent.confirm_access().await?;
    let name = suprowire::project_return_name(&suprowire::sha256(&access.token));
    let path = returns_dir()?.join(format!("{}.json", parent.generation));
    if !path.try_exists()? {
        profile::provision(&access,&path,"register",json!({
            "project_for":parent.agent,"name":name,"visibility":"private","creation_type":"automatic"
        })).await?;
    }
    let peer = profile::load(&path)?;
    if peer.identity() != parent.origin {
        return Err(wrong_identity());
    }
    let info = peer.call("suprowire_identity", json!({})).await?;
    let address = info["agent"].as_str().ok_or_else(bad_response)?;
    let target = Address::parse(&parent.agent).ok_or_else(wrong_identity)?;
    let expected = Address {
        owner: target.owner,
        namespace: target.namespace,
        agent: &name,
    };
    if address != expected.to_string()
        || info["visibility"] != "private"
        || info["creation_type"] != "automatic"
        || info["namespace"] != target.namespace
        || Some(positive_id(&info, "namespace_id")?) != parent.namespace_id
        || info["contacts"]
            .as_array()
            .is_none_or(|a| a.len() != 1 || a[0]["agent"] != parent.agent)
    {
        return Err(wrong_identity());
    }
    let _guard = super::pairing_lock().await?;
    // The address now exists on the server. Repeat only this local step,
    // never the registration, while another process holds the database.
    let generation = super::when_free(|| {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if paired_target(&tx, project, to, origin)?
            .is_none_or(|b| b.generation != parent.generation || b.agent != parent.agent)
        {
            return Err(unavailable());
        }
        super::verify_direct_source(
            &tx,
            &agent,
            agent.paired.as_ref().ok_or_else(wrong_identity)?,
        )?;
        let generation = Uuid::new_v4().to_string();
        // Inherit the proven checkout, never the transient worktree of the first caller.
        let added=tx.execute("INSERT INTO bindings(project,host,profile,origin,namespace,agent,generation,credential,state,namespace_id,agent_id,visibility,creation_type)
            SELECT project,?1,?2,origin,namespace,?3,?4,?5,'waiting',namespace_id,?6,'private','automatic'
            FROM bindings WHERE generation=?7 ON CONFLICT(origin,agent) DO NOTHING",
            params![host.key(),super::private_path(&path)?,address,generation,fingerprint(&json!(peer.token)),positive_id(&info,"agent_id")?,parent.generation])?;
        if added != 1 {
            return Err(unavailable());
        }
        tx.execute("INSERT INTO work_senders VALUES(?)", [&generation])?;
        tx.commit()?;
        Ok(generation)
    })
    .await?;
    super::when_free(|| work::by_generation(conn, &generation)).await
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
        Ok(b) => {
            work::check_return_target(&conn, &b, Some(to)).await?;
            return Ok(b);
        }
        other => return other,
    }
    let project = match root {
        Some(path) => path.to_owned(),
        None => project()?,
    };
    // Keep an enrolled account's existing first-send path on older servers
    // and before the first event socket opens. Never infer an enrollment
    // from a chat, a same-named tenant, or a stale file.
    if let Some(parent) = paired_target(&conn, &project, to, origin)?
        && (Address::parse(to).is_none() || !has_primary(&conn, &parent)?)
    {
        return project_return(&mut conn, host, &project, parent, to, origin).await;
    }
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
    // The address now exists on the server. Repeat only this local step,
    // never the registration, while another process holds the database.
    let generation = super::when_free(|| {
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
        Ok(generation)
    })
    .await?;
    super::when_free(|| work::by_generation(&conn, &generation)).await
}

fn has_primary(conn: &Connection, parent: &Binding) -> Result<bool> {
    let owner = Address::parse(&parent.agent)
        .ok_or_else(wrong_identity)?
        .owner;
    let path=conn.query_row("SELECT owner FROM accounts WHERE origin=? AND namespace=? AND username=? AND owner IS NOT NULL",
        params![parent.origin,parent.namespace,owner],|r|r.get::<_,String>(0)).optional()?;
    let Some(path) = path else { return Ok(false) };
    let file = Path::new(&path);
    Ok(!crate::cloud::device::address_profile(file) && file.try_exists()?)
}
