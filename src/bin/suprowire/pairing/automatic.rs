//! Create a reply route for an explicit send. No host session, inbox or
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

fn missing_owner(source: &str) -> Error {
    work::missing_sender(&format!(
        "Connect the owner profile for source workspace {source} on this device."
    ))
}

fn matches_contact(address: &str, to: &str) -> bool {
    Address::parse(address).is_some_and(|a| {
        address == to || a.agent == to || to.split_once(':') == Some((a.owner, a.agent))
    })
}

// Only the client provisions a cross-workspace sender under this directory.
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

// Never switch a retry to a different address. This preflight is only for
// a new send through a private, client-created cross-workspace profile.
pub(super) async fn check_project(binding: &Binding) -> Result<()> {
    let Some(source) = source_workspace(binding)? else {
        return Ok(());
    };
    let client = binding.client()?;
    let (base, org) = crate::workspace::tenant(client.endpoint())?;
    match client.call("me", json!({})).await {
        Ok(me) if me["agent"] == binding.agent && me["creation_type"] == "automatic" => Ok(()),
        Ok(_) => Err(wrong_identity()),
        Err(e) if deleted(&e) => {
            super::retire_binding(binding, &e).await?;
            Err(unavailable())
        }
        Err(e) if e.status == 401 => Err(inactive(base, org, source)),
        Err(e) => Err(e),
    }
}

fn deleted(error: &Error) -> bool {
    error.status == 410 && error.code == "agent_deleted"
}

fn inactive(base: &str, org: &str, source: &str) -> Error {
    Error::new(
        401,
        "sender_inactive",
        format!(
            "This private sender is disabled or revoked. Check sending permission for {source} at \
         {base}/cloud?team={org}&workspace={source}&permission=sender#workspaces. No message was sent."
        ),
    )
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
    // Source of a narrowly scoped sender, never an owner of the destination.
    cloud_source: Option<(String, Option<i64>)>,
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

    async fn cloud_sender(
        &self,
        host: Host,
        root: &str,
        to: &str,
        source: &str,
        source_id: Option<i64>,
    ) -> Result<(String, String, Value)> {
        let path = self
            .owner
            .as_deref()
            .map(Path::new)
            .ok_or_else(|| missing_owner(source))?;
        if !path.try_exists()? {
            return Err(missing_owner(source));
        }
        let owner = profile::load(path)?;
        if owner.identity() != self.origin {
            return Err(wrong_identity());
        }
        let (base, org) = crate::workspace::tenant(owner.endpoint())?;
        let me = owner.call("me", json!({})).await?;
        if me["owner"] != self.username
            || me["namespace"] != source
            || source_id.is_some_and(|id| me["namespace_id"] != id)
            || !matches!(me["role"].as_str(), Some("member" | "admin"))
        {
            return Err(wrong_identity());
        }
        let checkout = projects::main_checkout(Path::new(root));
        let mut suffix = fingerprint(&json!([
            self.device,
            self.origin,
            owner.token,
            checkout.as_deref().and_then(Path::to_str).unwrap_or(root),
            self.namespace,
            host.key(),
            "own-work"
        ]));
        let dir = crate::receiver::state_dir(None)?
            .join("work-profiles")
            .join(source);
        // Keep retired credentials separate from the replacement. Never
        // overwrite a key or reuse the peer's pin for the deleted address.
        let (file, name, client, info) = loop {
            let name = format!("{}-{}", host.key(), &suffix[..10]);
            let file = dir.join(format!("{suffix}.json"));
            let existing = file.try_exists()?;
            if !existing {
                let request = json!({"action":"sender","to":to,"name":name});
                if let Err(error) =
                    profile::provision(&owner, &file, "cloud_workspace", request).await
                {
                    if error.status == 403 && error.code == "sender_owner_required" {
                        return Err(Error::new(
                            403,
                            error.code,
                            "Only the organization owner can enable cross-workspace sending. \
                             Connect your own account in the destination workspace before sending.",
                        ));
                    }
                    if error.status != 403 || error.code != "sender_permission_required" {
                        return Err(error);
                    }
                    let link = format!(
                        "{base}/cloud?team={org}&workspace={source}&permission=sender#workspaces"
                    );
                    return Err(Error::new(
                        403,
                        error.code,
                        format!(
                            "Enable sending to your own agents from {source} at {link}. No message was sent."
                        ),
                    ));
                }
            }
            let client = profile::load(&file)?;
            if client.identity() != self.origin {
                return Err(wrong_identity());
            }
            match client.call("suprowire_identity", json!({})).await {
                Ok(info) => break (file, name, client, info),
                Err(e) if existing && e.status == 410 => {
                    // A WebSocket upgrade has only an HTTP status. Require
                    // the explicit retirement code on this same credential.
                    if !deleted(&e)
                        && !matches!(client.call("me", json!({})).await, Err(proof) if deleted(&proof))
                    {
                        return Err(e);
                    }
                    suffix = fingerprint(&json!([suffix, client.token, "retired"]));
                }
                Err(e) if e.status == 401 => return Err(inactive(base, org, source)),
                Err(e) => return Err(e),
            }
        };
        self.check(client.identity(), &info)?;
        if info["visibility"] != "private"
            || profile::creation_type(&info) != Some("automatic")
            || !info["agent"]
                .as_str()
                .and_then(Address::parse)
                .is_some_and(|a| {
                    a.agent == name && a.owner == self.username && a.namespace == self.namespace
                })
        {
            return Err(wrong_identity());
        }
        Ok((
            path_str(&file)?.to_owned(),
            fingerprint(&json!(client.token)),
            info,
        ))
    }

    async fn sender(&self, host: Host, root: &str, to: &str) -> Result<(String, String, Value)> {
        if let Some((source, id)) = &self.cloud_source {
            return self.cloud_sender(host, root, to, source, *id).await;
        }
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

// Do not probe a list of servers to discover a recipient. Only a pinned
// Cloud account of the addressed owner can request a private reply route.
// Prefer the current chat, then a main pairing in this repository. A route
// created only to receive replies is not evidence of a main pairing.
fn cloud_account(
    conn: &Connection,
    host: Host,
    to: &str,
    root: &str,
    origin: Option<&str>,
    context: Option<&Binding>,
) -> Result<Option<(Account, bool)>> {
    let Some(address) = Address::parse(to) else {
        return Ok(None);
    };
    let context = context.filter(|b| origin.is_none_or(|o| o == b.origin));
    if let Some(chat) = context
        && !conn
            .prepare("SELECT 1 FROM active_receivers WHERE generation=?")?
            .exists([&chat.generation])?
    {
        return Err(unavailable());
    }
    let scope = projects::Scope::at(conn, Path::new(root))?.generations();
    // Disconnecting one address must not hide another active main chat in
    // that workspace. Without such a chat, keep respecting the disconnect.
    // Even without a local owner key a main chat identifies the project.
    // It can reuse its own active route, but cannot create a new one.
    let mut statement = conn.prepare(
        "WITH project AS (SELECT * FROM bindings WHERE generation IN (SELECT value FROM json_each(?5)))
         SELECT a.origin,a.owner,a.namespace,a.namespace_id,s.device,b.session IS NOT NULL
         FROM accounts a CROSS JOIN setup s
         LEFT JOIN project b ON b.origin=a.origin AND b.namespace=a.namespace
           AND b.generation IN active_receivers AND b.agent GLOB a.username||'/*'
         WHERE a.username=?1 AND a.namespace<>?2 AND (?3 IS NULL OR a.origin=?3)
           AND (a.owner IS NOT NULL OR b.session IS NOT NULL)
           AND (b.session IS NOT NULL OR NOT EXISTS (SELECT 1 FROM project blocked WHERE blocked.origin=a.origin
              AND blocked.namespace=a.namespace AND blocked.state IN ('off','disabled')))
         ORDER BY a.namespace=?4 DESC, b.session IS NOT NULL DESC, b.host=?6 DESC,
              b.project=?7 DESC, a.owner IS NOT NULL DESC, a.preferred DESC, a.namespace")?;
    let rows = statement.query_map(
        params![
            address.owner,
            address.namespace,
            origin.or_else(|| context.map(|b| b.origin.as_str())),
            context.map(|b| &b.namespace),
            scope,
            host.key(),
            root
        ],
        |r| {
            Ok((
                Account {
                    origin: r.get(0)?,
                    owner: r.get(1)?,
                    cloud_source: Some((r.get(2)?, r.get(3)?)),
                    device: r.get(4)?,
                    username: address.owner.into(),
                    namespace: address.namespace.into(),
                    id: None,
                    first: None,
                },
                r.get(5)?,
            ))
        },
    )?;
    let mut selected: Option<(Account, bool)> = None;
    for row in rows {
        let (row, main) = row?;
        if crate::workspace::tenant(&crate::cutover::endpoint(&row.origin)).is_err() {
            continue;
        }
        match &selected {
            Some((first, _)) if first.origin != row.origin => {
                return Err(Error::local(
                    "ambiguous_account",
                    "Several organizations can send to your own addresses. Select one with --server.",
                ));
            }
            Some(_) => (),
            None => selected = Some((row, main)),
        }
    }
    if let Some(chat) = context
        && Address::parse(&chat.agent).is_some_and(|a| a.owner == address.owner)
        && crate::workspace::tenant(&crate::cutover::endpoint(&chat.origin)).is_ok()
    {
        let Some((name, id)) = selected
            .as_mut()
            .and_then(|(a, _)| a.cloud_source.as_mut())
            .filter(|(name, _)| name == &chat.namespace)
        else {
            return Err(missing_owner(&chat.namespace));
        };
        if id.zip(chat.namespace_id).is_some_and(|(a, b)| a != b) {
            return Err(work::missing_sender(&format!(
                "The source workspace IDs for {name} disagree. Run 'suprowire status' to sync."
            )));
        }
        // A pre-sync record can lack an ID. Keep every known constraint
        // for the owner /me check before requesting a sender.
        *id = id.or(chat.namespace_id);
    }
    Ok(selected)
}

// Apply the same grant preference as for provisioning. Only consider
// private cross-workspace routes, never ordinary local senders.
pub(super) fn prefer_route(
    conn: &Connection,
    host: Host,
    to: &str,
    context: Option<&Binding>,
    candidates: &mut Vec<Binding>,
) -> Result<()> {
    let Some(first) = candidates.first() else {
        return Ok(());
    };
    let mut different = false;
    for candidate in candidates.iter() {
        if !candidate.session.is_empty() || source_workspace(candidate)?.is_none() {
            return Ok(());
        }
        different |= candidate.profile.parent() != first.profile.parent();
    }
    // project_sender has already rejected conflicting origins.
    let preferred = cloud_account(
        conn,
        host,
        to,
        path_str(&project()?)?,
        Some(&first.origin),
        context,
    )?;
    if let Some((account, main)) = preferred
        && let Some((name, _)) = account.cloud_source
    {
        let dir = crate::receiver::state_dir(None)?
            .join("work-profiles")
            .join(name);
        let matches = |b: &Binding| b.profile.parent() == Some(&dir);
        // A main chat with no matching route needs a new one. Do not
        // substitute a grant from another workspace, even in the same app.
        if main || context.is_some() || candidates.iter().any(matches) {
            candidates.retain(matches);
            return Ok(());
        }
    }
    if different {
        let mut options = Vec::new();
        for b in candidates {
            if let Some(source) = source_workspace(b)? {
                options.push(format!("{} (via {source})", b.agent));
            }
        }
        return Err(Error::local(
            "ambiguous_sender",
            format!(
                "Choose the sender with from. Available addresses: {}.",
                options.join(", ")
            ),
        ));
    }
    Ok(())
}

fn account(
    conn: &Connection,
    host: Host,
    to: &str,
    root: &str,
    origin: Option<&str>,
    source: work::Source<'_>,
) -> Result<Account> {
    let context = source.chat();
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
                    cloud_source: None,
                })
            },
        )
        .optional()?;
    // A reply address from another project also pins the destination to
    // its organization, but does not install a local owner for it.
    let owner_missing = account.as_ref().is_none_or(|a| {
        a.owner.is_none()
            && a.first.is_none()
            && Address::parse(to).is_some_and(|target| target.owner == a.username)
    });
    let account = if let work::Source::Explicit(source) = source {
        // An explicit cross-workspace source is a constraint, not a hint.
        // Check the exact pairing again under the lock after provisioning.
        let current = work::project_sender(
            conn,
            host,
            Some(&source.agent),
            None,
            origin,
            work::Source::Project,
            Some(Path::new(root)),
        )?;
        if current.generation != source.generation
            || current.session.is_empty()
            || account
                .as_ref()
                .is_some_and(|a| Address::parse(to).is_none_or(|t| t.owner != a.username))
        {
            return Err(unavailable());
        }
        cloud_account(conn, host, to, root, origin, Some(source))?.map(|(a, _)| a)
    } else if owner_missing
        && !resolved
            .as_ref()
            .zip(context)
            .is_some_and(|(url, source)| url != &source.origin)
    {
        cloud_account(
            conn,
            host,
            to,
            root,
            origin.or(resolved.as_deref()),
            context,
        )?
        .map(|(a, _)| a)
        .or(account)
    } else {
        account
    };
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
    source: work::Source<'_>,
    root: Option<&Path>,
) -> Result<Binding> {
    // Only first sends compete during network I/O. Connecting and disconnecting
    // must not wait for an unrelated directory or registration request.
    let _provision = super::change_lock("automatic.lock").await?;
    let mut conn = db()?;
    match work::project_sender(&conn, host, None, Some(to), origin, source, root) {
        Err(e) if e.code == "no_project_sender" => {}
        other => return other,
    }
    let project = match root {
        Some(path) => path.to_owned(),
        None => project()?,
    };
    let root = path_str(&project)?;
    let selected = account(&conn, host, to, root, origin, source)?;
    let (path, credential, info) = selected.sender(host, root, to).await?;
    let agent = info["agent"].as_str().ok_or_else(bad_response)?;
    let namespace_id = positive_id(&info, "namespace_id")?;
    let agent_id = positive_id(&info, "agent_id")?;
    let visibility = info["visibility"].as_str().ok_or_else(bad_response)?;

    // Recheck local authorization under the pairing lock after the network
    // calls. A simultaneous disconnect, recovery or account change wins.
    let _guard = super::pairing_lock().await?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if account(&tx, host, to, root, origin, source)? != selected {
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
