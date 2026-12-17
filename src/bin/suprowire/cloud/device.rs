//! An additional Cloud credential belongs to one workspace on this computer.
//! Neither a Cloud management session nor a chat token grants this authority.
//! Save the random credential before the first POST so interrupted enrollment
//! can resume without changing a mailbox or disclosing the secret to the host.
use super::{
    bad_response,
    command::{Command, Selection, hex},
};
use crate::{client::Client, cutover, pairing, receiver, workspace};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::Read,
    path::{Path, PathBuf},
};
use suprowire::{Address, Error, Result, files, fingerprint, name, new_token, token};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    endpoint: String,
    // Address-only profiles double as a native profile after browser approval.
    // Keep the original local pin even on migrated installations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    address: String,
    scope: String,
    name: String,
    token: String,
}

fn path(endpoint: &str, address: &str, scope: &str) -> Result<PathBuf> {
    let a = Address::parse(address).ok_or_else(bad_response)?;
    let id = fingerprint(&json!([endpoint, a.owner, a.namespace, scope]));
    if scope == "addresses" {
        return Ok(receiver::state_dir(None)?
            .canonicalize()?
            .join("address-profiles")
            .join(id)
            .join("owner.json"));
    }
    Ok(receiver::state_dir(None)?.join(format!("workspace-access-{id}.json")))
}

fn load(file: &Path, endpoint: &str, address: &str, scope: &str) -> Result<Option<Grant>> {
    if !file.try_exists()? {
        return Ok(None);
    }
    let invalid = || {
        Error::local(
            "invalid_device",
            "Check this computer's workspace authorization file.",
        )
    };
    let g: Grant =
        serde_json::from_reader(files::open(file, false)?.take(4096)).map_err(|_| invalid())?;
    if g.endpoint != endpoint
        || (scope == "addresses"
            && !g
                .url
                .as_deref()
                .is_some_and(|url| cutover::endpoint(url) == endpoint))
        || (scope != "addresses" && g.url.is_some())
        || g.scope != scope
        || !token(&g.token)
        || path(endpoint, &g.address, scope)? != path(endpoint, address, scope)?
        || !label(&g.name)
    {
        return Err(invalid());
    }
    Ok(Some(g))
}

fn label(s: &str) -> bool {
    !s.is_empty()
        && s.trim() == s
        && s.chars().count() <= 48
        && s.chars().all(|c| c.is_alphanumeric() || " ._-".contains(c))
}

// A pending, denied or revoked request must never supersede a normal
// profile that the user already has (or installs later).
pub(crate) fn address_profile(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name == "owner.json")
        && receiver::state_dir(None).is_ok_and(|state| {
            state.canonicalize().is_ok_and(|state| {
                path.parent().and_then(Path::parent)
                    == Some(state.join("address-profiles").as_path())
            })
        })
}

fn primary(origin: &str, ns: &str) -> Result<Option<Client>> {
    match pairing::owner_path_for(Some(ns), Some(origin)) {
        Ok(path) if address_profile(&path) => Ok(None),
        Ok(path) if path.try_exists()? => {
            let client = crate::profile::load(&path)?;
            if client.identity() != origin {
                return Err(Error::invalid("workspace profile"));
            }
            Ok(Some(client))
        }
        Ok(_) => Ok(None),
        Err(e) if e.code == "no_owner" => Ok(None),
        Err(e) => Err(e),
    }
}

async fn primary_status(owner: &Client, source: &pairing::Binding, scope: &str) -> Result<Value> {
    let a = Address::parse(&source.agent).ok_or_else(bad_response)?;
    let (base, org) = workspace::tenant(owner.endpoint())?;
    let me = owner.call("me", json!({})).await?;
    if me["owner"] != a.owner
        || me["namespace"] != a.namespace
        || !matches!(me["role"].as_str(), Some("admin" | "member"))
    {
        return Err(Error::invalid("workspace owner identity"));
    }
    if scope == "addresses" {
        owner.call("agents", json!({})).await?;
        return Ok(
            json!({"profile":"owner","namespace":a.namespace,"organization":org,
            "scope":scope,"address":source.agent,"state":"active","can_send":false}),
        );
    }
    let (action, permission, required) = if scope == "send" {
        ("sender_contacts", "sender", "sender_permission_required")
    } else {
        ("list", "management", "workspace_permission_required")
    };
    let mut out = json!({"profile":"owner","namespace":a.namespace,"organization":org,"scope":scope,"address":source.agent});
    match owner
        .call("cloud_workspace", json!({"action":action}))
        .await
    {
        Ok(_) => out["state"] = json!("active"),
        Err(e) if e.status == 403 && e.code == required => {
            out["state"] = json!("disabled");
            out["settings_url"] = json!(format!(
                "{base}/cloud?team={org}&workspace={}&permission={permission}#workspaces",
                a.namespace
            ));
        }
        Err(e) => return Err(e),
    }
    out["can_send"] = json!(scope == "send" && out["state"] == "active");
    Ok(out)
}

// Send and management credentials are never installed in accounts.owner.
pub(crate) fn sender(origin: &str, address: &str) -> Result<Option<Client>> {
    let endpoint = cutover::endpoint(origin);
    if workspace::tenant(&endpoint).is_err() {
        return Ok(None);
    }
    let file = path(&endpoint, address, "send")?;
    if !file.try_exists()?
        || primary(
            origin,
            Address::parse(address).ok_or_else(bad_response)?.namespace,
        )?
        .is_some()
    {
        return Ok(None);
    }
    load(&file, &endpoint, address, "send")?
        .map(|g| Client::new(origin, g.token))
        .transpose()
}

fn candidates(
    namespace: &str,
    org: Option<&str>,
    from: Option<&str>,
) -> Result<Vec<pairing::Binding>> {
    if !name(namespace)
        || org.is_some_and(|id| !hex(id))
        || from.is_some_and(|s| Address::parse(s).is_none_or(|a| a.namespace != namespace))
    {
        return Err(Error::invalid("workspace, organization or source address"));
    }
    let conn = pairing::db()?;
    let mut stmt = conn.prepare(
        "SELECT generation FROM bindings WHERE namespace=?1
        AND (?2 IS NULL OR agent=?2) AND session IS NOT NULL AND session<>''
        AND generation IN active_receivers AND generation NOT IN work_senders
        ORDER BY host='codex' DESC,agent,generation",
    )?;
    let mut rows = Vec::new();
    for id in stmt.query_map(params![namespace, from], |r| r.get::<_, String>(0))? {
        let binding = pairing::work::by_generation(&conn, &id?)?;
        let endpoint = cutover::endpoint(binding.origin());
        if let Ok((_, tenant)) = workspace::tenant(&endpoint)
            && org.is_none_or(|id| id == tenant)
            && Address::parse(&binding.agent).is_some_and(|a| a.namespace == namespace)
        {
            rows.push(binding);
        }
    }
    Ok(rows)
}

fn ambiguous() -> Error {
    Error::local(
        "ambiguous_workspace",
        "Select one local Cloud account with --org and --from (org_id and from in MCP).",
    )
}

pub(crate) fn management(namespace: &str, server: Option<&str>) -> Result<Option<(Client, Value)>> {
    let mut selected = None;
    let mut account = None;
    for b in candidates(namespace, None, None)? {
        let endpoint = cutover::endpoint(b.origin());
        if server.is_some_and(|s| cutover::endpoint(s) != endpoint) {
            continue;
        }
        let file = path(&endpoint, &b.agent, "manage")?;
        if account.as_ref().is_some_and(|prior| prior != &file) {
            return Err(ambiguous());
        }
        account = Some(file.clone());
        if let Some(g) = load(&file, &endpoint, &b.agent, "manage")?
            && g.address == b.agent
        {
            b.client()?;
            let a = Address::parse(&b.agent).ok_or_else(bad_response)?;
            selected = Some((
                Client::new(b.origin(), g.token)?,
                json!({"owner":a.owner,"namespace":a.namespace,"role":"device"}),
            ));
        }
    }
    Ok(selected)
}

pub(super) enum Action<'a> {
    Start(&'a Selection, Option<&'a str>),
    Check(&'a Selection),
    List(&'a Selection),
    Revoke(&'a Selection, &'a str),
}
impl<'a> Action<'a> {
    pub(super) fn parse(c: &'a Command) -> Option<Self> {
        Some(match c {
            Command::Authorize { selection, name } => Self::Start(selection, name.as_deref()),
            Command::Authorization(s) => Self::Check(s),
            Command::Devices(s) => Self::List(s),
            Command::RevokeDevice { selection, id } => Self::Revoke(selection, id),
            _ => return None,
        })
    }
}

async fn call(chat: &Client, g: &Grant, mut body: Value) -> Result<Value> {
    let paired = chat.paired.as_ref().ok_or_else(bad_response)?;
    pairing::verify_direct_source(&pairing::db()?, chat, paired)?;
    body["token"] = json!(g.token);
    body["address"] = json!(paired.address);
    let response = chat.raw_call("cloud_workspace", body).await?;
    if response.to_string().contains(&g.token) || response.to_string().contains(&chat.token) {
        return Err(bad_response());
    }
    pairing::verify_direct_source(&pairing::db()?, chat, paired)?;
    Ok(response)
}

fn device(row: &Value, origin: &str, address: &str) -> Result<Value> {
    let id = row["id"]
        .as_str()
        .filter(|s| hex(s))
        .ok_or_else(bad_response)?;
    let source = Address::parse(address).ok_or_else(bad_response)?;
    let a = row["address"]
        .as_str()
        .and_then(Address::parse)
        .ok_or_else(bad_response)?;
    if a.owner != source.owner
        || a.namespace != source.namespace
        || !row["name"].as_str().is_some_and(label)
        || !matches!(row["scope"].as_str(), Some("send" | "manage" | "addresses"))
        || !matches!(
            row["state"].as_str(),
            Some("active" | "pending" | "expired" | "denied" | "revoked")
        )
    {
        return Err(bad_response());
    }
    Ok(
        json!({"id":id,"name":row["name"],"state":row["state"],"scope":row["scope"],
        "address":row["address"],"namespace":a.namespace,"organization":workspace::tenant(origin)?.1}),
    )
}

fn verified(row: &Value, g: &Grant, show_code: bool) -> Result<Value> {
    if row["state"] == "missing" {
        return Ok(json!({"state":"missing"}));
    }
    let mut result = device(row, &g.endpoint, &g.address)?;
    if row["address"] != g.address
        || row["name"] != g.name
        || row["scope"] != g.scope
        || row["namespace"] != result["namespace"]
        || row["organization"] != result["organization"]
    {
        return Err(bad_response());
    }
    result["can_send"] = json!(row["state"] == "active" && g.scope == "send");
    if row["state"] == "pending" {
        let (base, org) = workspace::tenant(&g.endpoint)?;
        let id = row["id"].as_str().ok_or_else(bad_response)?;
        let ns = row["namespace"].as_str().ok_or_else(bad_response)?;
        result["expires_at"] = json!(
            row["expires_at"]
                .as_i64()
                .filter(|n| *n > 0)
                .ok_or_else(bad_response)?
        );
        if show_code {
            result["verification_url"] = json!(format!(
                "{base}/cloud?team={org}&workspace={ns}&access={id}#workspaces"
            ));
            result["code"] = json!(
                row["code"]
                    .as_str()
                    .filter(|s| s.len() == 8 && s.bytes().all(|c| c.is_ascii_digit()))
                    .ok_or_else(bad_response)?
            );
            result["instructions"] = json!(
                "Open the link yourself. Verify the device, address and permission and enter the separate code. Never forward the code. Then check cloud authorization."
            );
        }
    }
    Ok(result)
}

pub(super) async fn execute(
    action: Action<'_>,
    org: Option<&str>,
    dev: Option<&str>,
) -> Result<Value> {
    use Action::*;
    let (s, requested) = match action {
        Start(s, name) => (s, name),
        Check(s) | List(s) | Revoke(s, _) => (s, None),
    };
    let scope = s.scope.as_deref().unwrap_or("send");
    if !matches!(scope, "send" | "manage" | "addresses")
        || requested.is_some_and(|s| !label(s))
        || matches!(action, Revoke(_,id) if !hex(id))
    {
        return Err(Error::invalid("scope, device name or device ID"));
    }
    let mut rows = candidates(&s.workspace, org, s.from.as_deref())?;
    if let Some(base) = dev {
        let http = super::CloudConnection::new(Some(base))?;
        rows.retain(|b| {
            workspace::tenant(&cutover::endpoint(b.origin()))
                .is_ok_and(|(base, _)| base == http.base())
        });
    }
    let first = rows.first().ok_or_else(|| {
        Error::local(
            "not_paired",
            "Select a connected Cloud chat in this workspace on this computer.",
        )
    })?;
    let endpoint = cutover::endpoint(first.origin()).into_owned();
    let file = path(&endpoint, &first.agent, scope)?;
    for b in &rows {
        if path(&cutover::endpoint(b.origin()), &b.agent, scope)? != file {
            return Err(ambiguous());
        }
    }
    if matches!(action, Start(..) | Check(_))
        && let Some(owner) = primary(first.origin(), &s.workspace)?
    {
        first.client()?;
        return primary_status(&owner, first, scope).await;
    }
    if scope == "addresses" {
        files::mkdir(files::parent(&file))?;
    }
    let lock = files::open(&file.with_extension("lock"), true)?;
    lock.try_lock().map_err(|_| {
        Error::local(
            "device_busy",
            "A workspace authorization is already in progress.",
        )
    })?;
    let saved = load(&file, &endpoint, &first.agent, scope)?;
    let source = saved
        .as_ref()
        .and_then(|g| rows.iter().find(|b| b.agent == g.address))
        .unwrap_or(first);
    let chat = source.client()?;
    if let Some(g) = saved.as_ref() {
        let status = verified(
            &call(&chat, g, json!({"action":"device_status"})).await?,
            g,
            false,
        )?;
        if source.agent != g.address
            && !matches!(
                status["state"].as_str(),
                Some("revoked" | "expired" | "denied")
            )
        {
            return Err(Error::local(
                "wrong_identity",
                "Use the original paired address. If it is gone, revoke that device in Cloud Workspaces.",
            ));
        }
        if scope == "addresses" {
            if status["state"] == "active" && matches!(action, Start(..) | Check(_)) {
                activate(&file, source, &chat).await?;
            } else if status["state"] != "active" {
                if status["state"] != "pending" {
                    stop_watching(&file);
                }
                forget(&file)?;
            }
        }
        match action {
            Check(_) => return Ok(status),
            Start(..) if status["state"] == "active" => return Ok(status),
            Start(..) => {}
            _ if status["state"] != "active" => {
                return Err(Error::local(
                    "device_not_active",
                    "Use Cloud Workspaces to check this authorization.",
                ));
            }
            List(_) => {
                let data = call(&chat, g, json!({"action":"list_devices"})).await?;
                let rows = data["devices"].as_array().ok_or_else(bad_response)?;
                let devices = rows
                    .iter()
                    .map(|r| device(r, &endpoint, &g.address))
                    .collect::<Result<Vec<_>>>()?;
                return Ok(json!({"devices":devices,"current_id":status["id"]}));
            }
            Revoke(_, id) => {
                let result = call(&chat, g, json!({"action":"revoke_device","id":id})).await?;
                if result["ok"] != true {
                    return Err(bad_response());
                }
                if scope == "addresses" && status["id"] == id {
                    stop_watching(&file);
                    forget(&file)?;
                }
                return Ok(json!({"ok":true,"id":id}));
            }
        }
        if matches!(status["state"].as_str(), Some("missing" | "pending")) {
            let result = call(
                &chat,
                g,
                json!({"action":"authorize_device","scope":scope,"name":g.name}),
            )
            .await?;
            return requested_access(&result, g, &file);
        }
    }
    if !matches!(action, Start(..)) {
        return Ok(
            json!({"state":"missing","namespace":s.workspace,"scope":scope,"can_send":false}),
        );
    }
    let g = Grant {
        endpoint,
        url: (scope == "addresses").then(|| source.origin().to_owned()),
        address: source.agent.clone(),
        scope: scope.into(),
        name: requested.unwrap_or("SuproWire").into(),
        token: new_token()?,
    };
    let temp = tempfile::NamedTempFile::new_in(files::parent(&file))?;
    serde_json::to_writer(temp.as_file(), &g)
        .map_err(|_| Error::local("device_storage", "Could not save this device."))?;
    temp.as_file().sync_all()?;
    if saved.is_none() {
        files::publish(&temp, &file)?;
    } else {
        // Only a terminal response to our exact credential allows a new request.
        temp.persist(&file).map_err(|e| e.error)?;
        #[cfg(unix)]
        std::fs::File::open(files::parent(&file))?.sync_all()?;
    }
    let result = call(
        &chat,
        &g,
        json!({"action":"authorize_device","scope":scope,"name":g.name}),
    )
    .await?;
    requested_access(&result, &g, &file)
}

fn requested_access(result: &Value, g: &Grant, file: &Path) -> Result<Value> {
    let status = verified(result, g, true)?;
    if g.scope == "addresses" && status["state"] == "pending" {
        // An empty marker is sufficient. No code, link or credential goes
        // into the supervisor queue. Only a verified pending request gets one.
        files::open(&file.with_extension("requested"), true)?
            .set_modified(std::time::SystemTime::now())?;
    }
    Ok(status)
}

fn stop_watching(file: &Path) {
    let _ = std::fs::remove_file(file.with_extension("requested"));
}

// Use the original local binding. Never issue or reissue an authorization
// in the background. The same check works after a receiver restart.
async fn finish_requested(file: &Path) -> Result<()> {
    let lock = files::open(&file.with_extension("lock"), true)?;
    if lock.try_lock().is_err() {
        return Ok(());
    }
    let marker = file.with_extension("requested");
    let age = files::open(&marker, false)?
        .metadata()?
        .modified()?
        .elapsed()
        .unwrap_or_default();
    if age.as_secs() > 600 {
        stop_watching(file);
        return Ok(());
    }
    let g: Grant = serde_json::from_reader(files::open(file, false)?.take(4096))
        .map_err(|_| bad_response())?;
    let addr = Address::parse(&g.address).ok_or_else(bad_response)?;
    let (_, org) = workspace::tenant(&g.endpoint)?;
    if path(&g.endpoint, &g.address, "addresses")? != file {
        return Err(bad_response());
    }
    for source in candidates(addr.namespace, Some(org), Some(&g.address))? {
        if g.url.as_deref() != Some(source.origin())
            || g.endpoint != cutover::endpoint(source.origin())
        {
            continue;
        }
        let grant =
            load(file, &g.endpoint, &source.agent, "addresses")?.ok_or_else(bad_response)?;
        let chat = source.client()?;
        let data = call(&chat, &grant, json!({"action":"device_status"})).await?;
        let status = verified(&data, &grant, false)?;
        if status["state"] == "active" {
            activate(file, &source, &chat).await?;
        } else if status["state"] != "pending" {
            stop_watching(file);
        }
        break;
    }
    Ok(())
}

pub(crate) async fn watch_profiles() {
    use tokio::time::{Duration, sleep, timeout};
    let Ok(state) = receiver::state_dir(None) else {
        return;
    };
    let Ok(state) = state.canonicalize() else {
        return;
    };
    let dir = state.join("address-profiles");
    // At most one process checks pending approvals across all host apps.
    loop {
        sleep(Duration::from_secs(4)).await;
        if !dir.is_dir() {
            continue;
        }
        let Ok(_lock) = receiver::lock(&state.join("address-profiles.lock")) else {
            continue;
        };
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_dir())
                && entry.path().join("owner.requested").is_file()
            {
                let _ = timeout(
                    Duration::from_secs(10),
                    finish_requested(&entry.path().join("owner.json")),
                )
                .await;
            }
        }
    }
}

// Revocation must not erase a replacement owner, a configured sender,
// encryption keys or the original pairing.
pub(crate) fn forget(file: &Path) -> Result<()> {
    if !address_profile(file) {
        return Ok(());
    }
    let db = pairing::db()?;
    db.execute(
        "UPDATE accounts SET owner=NULL WHERE owner=?",
        [file.to_str().ok_or_else(bad_response)?],
    )?;
    Ok(())
}

async fn activate(file: &Path, source: &pairing::Binding, chat: &Client) -> Result<()> {
    let client = crate::profile::load(file)?;
    if client.identity() != source.origin() {
        return Err(bad_response());
    }
    let me = client.call("me", json!({})).await?;
    let address = Address::parse(&source.agent).ok_or_else(bad_response)?;
    if me["device_scope"] != "addresses"
        || me["role"] != "member"
        || me["server_admin"] != false
        || me["owner"] != address.owner
        || me["namespace"] != address.namespace
    {
        return Err(bad_response());
    }
    let _guard = pairing::pairing_lock().await?;
    pairing::verify_direct_source(
        &pairing::db()?,
        chat,
        chat.paired.as_ref().ok_or_else(bad_response)?,
    )?;
    pairing::remember_address_profile(file, &me, source)?;
    stop_watching(file);
    Ok(())
}

pub(crate) async fn personal(origin: &str, agent: &str) -> Result<Value> {
    let addr = Address::parse(agent).ok_or_else(bad_response)?;
    let selection = Selection {
        workspace: addr.namespace.to_owned(),
        from: Some(agent.to_owned()),
        scope: Some("addresses".into()),
    };
    let (_, org) = workspace::tenant(origin)?;
    execute(Action::Start(&selection, Some(addr.agent)), Some(org), None).await
}

#[test]
fn rejects_malformed_approvals_and_keeps_tokens_out_of_results() {
    let g = Grant {
        url: None,
        endpoint: "https://cloud.suprowire.dev/t/0123456789abcdef0123456789abcdef".into(),
        address: "alice/work/code".into(),
        scope: "send".into(),
        name: "Dev1".into(),
        token: new_token().unwrap(),
    };
    let raw = json!({"id":"aaaaaaaabbbbbbbbccccccccdddddddd","name":"Dev1","scope":"send","address":g.address,
        "state":"pending","namespace":"work","organization":"0123456789abcdef0123456789abcdef","token":g.token,
        "code":"00334455","expires_at":1234,"verification_url":"https://other.invalid"});
    let out = verified(&raw, &g, true).unwrap();
    assert!(
        out["verification_url"]
            .as_str()
            .unwrap()
            .starts_with("https://cloud.suprowire.dev/cloud?")
    );
    assert!(!out.to_string().contains(&g.token));
    assert!(verified(&raw, &g, false).unwrap().get("code").is_none());
    for key in [
        "id",
        "code",
        "organization",
        "address",
        "scope",
        "name",
        "state",
        "namespace",
    ] {
        let mut bad = raw.clone();
        bad[key] = json!("changed");
        assert!(verified(&bad, &g, true).is_err());
    }
}
