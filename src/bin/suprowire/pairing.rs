//! The network routes to an agent. Only this machine knows the local destination.
//! Store profile paths and opaque message IDs here, never keys or message bodies.
use crate::{
    client::{Client, bad_response},
    profile, receiver,
};
use clap::ValueEnum;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde_json::{Value, json};
use std::{
    env,
    path::{Path, PathBuf},
    time::Duration,
};
use suprowire::{Error, Result, address, canonical_id, files, fingerprint, name};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, ValueEnum, PartialEq, Eq)]
pub enum Host {
    Codex,
    Claude,
}
impl Host {
    pub fn key(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
        }
    }
    pub fn session(self, meta: Option<&str>) -> Result<String> {
        let var = match self {
            Self::Codex => "CODEX_THREAD_ID",
            Self::Claude => "CLAUDE_CODE_SESSION_ID",
        };
        let id = meta.map(str::to_owned).or_else(|| env::var(var).ok());
        id.filter(|s| canonical_id(s)).ok_or_else(|| {
            Error::local(
                "no_session",
                format!(
                    "Run this inside the intended {} chat. Missing or invalid {var}.",
                    self.key()
                ),
            )
        })
    }
    pub fn detect(chosen: Option<Self>) -> Result<Self> {
        if let Some(host) = chosen {
            return Ok(host);
        }
        match (
            env::var_os("CODEX_THREAD_ID"),
            env::var_os("CLAUDE_CODE_SESSION_ID"),
        ) {
            (Some(_), None) => Ok(Self::Codex),
            (None, Some(_)) => Ok(Self::Claude),
            _ => Err(Error::local(
                "no_session",
                "Run this in the intended chat. If nested, choose --client codex or --client claude.",
            )),
        }
    }
}

fn db() -> Result<Connection> {
    let path = receiver::state_dir(None, None)?.join("bindings.db");
    files::receiver_file(&path)?;
    let mut conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    conn.busy_timeout(Duration::from_secs(3))?;
    conn.execute_batch("PRAGMA trusted_schema=OFF;")?;
    if conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? < 4 {
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if tx.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? == 0 {
            let legacy = tx
                .prepare("SELECT 1 FROM sqlite_schema WHERE name='bindings'")?
                .exists([])?;
            if legacy {
                tx.execute_batch("ALTER TABLE bindings RENAME TO single_destination;")?;
            }
            tx.execute_batch(include_str!("pairing.sql"))?;
            if legacy {
                tx.execute_batch(
                    "INSERT INTO bindings SELECT *, 'main' FROM single_destination;
                    INSERT OR IGNORE INTO accounts
                    SELECT workspace,origin,substr(agent,1,instr(agent,'/')-1),owner,codex,claude,1
                    FROM single_destination JOIN setup ON (profile=codex OR profile=claude) LIMIT 1;
                    DROP TABLE single_destination;",
                )?;
            }
            tx.execute_batch("PRAGMA user_version=1;")?;
        }
        if tx.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? == 1 {
            tx.execute_batch(
                "ALTER TABLE notices ADD COLUMN desktop_pending INTEGER NOT NULL DEFAULT 0;
                 CREATE INDEX desktop_pending_notices ON notices(generation,seq) WHERE desktop_pending=1;
                 PRAGMA user_version=2;",
            )?;
        }
        if tx.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? == 2 {
            tx.execute_batch(
                "CREATE TABLE address_deletions(origin TEXT NOT NULL,workspace TEXT NOT NULL,
                 agent TEXT NOT NULL,agent_id INTEGER NOT NULL,generation TEXT,PRIMARY KEY(origin,workspace,agent));
                 PRAGMA user_version=3;"
            )?;
        }
        if tx.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? == 3 {
            tx.execute_batch(
                "ALTER TABLE accounts ADD COLUMN workspace_id INTEGER;
                 ALTER TABLE bindings ADD COLUMN workspace_id INTEGER;
                 ALTER TABLE address_deletions ADD COLUMN workspace_id INTEGER;
                 CREATE TABLE workspace_deletions(origin TEXT NOT NULL,workspace TEXT NOT NULL,
                    workspace_id INTEGER NOT NULL,PRIMARY KEY(origin,workspace));
                 PRAGMA user_version=4;",
            )?;
        }
        tx.commit()?;
    }
    Ok(conn)
}

fn project() -> Result<PathBuf> {
    let cwd = env::current_dir()?.canonicalize()?;
    Ok(cwd
        .ancestors()
        .find(|p| p.join(".git").exists())
        .unwrap_or(&cwd)
        .to_owned())
}
fn path_str(path: &Path) -> Result<&str> {
    path.to_str()
        .ok_or_else(|| Error::invalid("non-UTF-8 path"))
}
fn private_path(path: &Path) -> Result<String> {
    profile::load(path)?; // Reject symlinks before canonicalizing the path.
    Ok(path_str(&profile::expand(path).canonicalize()?)?.into())
}

// An earlier setup may have saved profiles without pairing the first chat.
// In that case no binding can tell the offline migration which workspace
// they belong to. Resolve through the authenticated setup path on first use.
pub async fn restore_defaults() -> Result<()> {
    let conn = db()?;
    if conn.prepare("SELECT 1 FROM accounts LIMIT 1")?.exists([])?
        || !conn
            .prepare("SELECT 1 FROM pragma_table_info('setup') WHERE name='owner'")?
            .exists([])?
    {
        return Ok(());
    }
    let defaults = conn
        .query_row(
            "SELECT owner,codex,claude FROM setup WHERE singleton=1",
            [],
            |r| Ok([r.get::<_, Option<String>>(0)?, r.get(1)?, r.get(2)?]),
        )
        .optional()?;
    if let Some(paths) = defaults
        && paths.iter().any(Option::is_some)
    {
        let [owner, codex, claude] = paths.each_ref().map(|p| p.as_deref().map(Path::new));
        setup(owner, codex, claude).await?;
    }
    Ok(())
}

pub async fn setup(
    owner: Option<&Path>,
    codex: Option<&Path>,
    claude: Option<&Path>,
) -> Result<Value> {
    if owner.is_none() && codex.is_none() && claude.is_none() {
        return Err(Error::invalid("setup (provide an owner or agent profile)"));
    }
    let mut identity_key = None;
    let mut defaults = Vec::new();
    for (kind, path) in [("owner", owner), ("codex", codex), ("claude", claude)] {
        let Some(path) = path else {
            defaults.push(None);
            continue;
        };
        let path = private_path(path)?;
        let client = profile::load(Path::new(&path))?;
        let identity = client.call("me", json!({})).await?;
        let key = (
            client.url,
            identity["workspace"]
                .as_str()
                .filter(|v| name(v))
                .ok_or_else(bad_response)?
                .to_owned(),
            identity["owner"]
                .as_str()
                .filter(|v| name(v))
                .ok_or_else(bad_response)?
                .to_owned(),
            identity["workspace_id"].as_i64(),
        );
        if identity_key.as_ref().is_some_and(|prior| prior != &key) {
            return Err(Error::invalid(
                "profiles for the same server, workspace and user",
            ));
        }
        identity_key = Some(key);
        if !matches!(
            (kind, identity["role"].as_str()),
            ("owner", Some("admin" | "member")) | ("codex" | "claude", Some("agent"))
        ) {
            return Err(Error::invalid(format!("{kind} profile").as_str()));
        }
        defaults.push(Some(path));
    }
    let (origin, ws, user, id) = identity_key.ok_or_else(bad_response)?;
    remember(&origin, &ws, &user, id, &defaults, true)?;
    Ok(
        json!({"server":origin,"workspace":ws,"owner":user,"automatic_registration":owner.is_some(),
        "codex_profile":codex.is_some(),"claude_profile":claude.is_some()}),
    )
}

fn remember(
    origin: &str,
    ws: &str,
    user: &str,
    id: Option<i64>,
    defaults: &[Option<String>],
    preferred: bool,
) -> Result<()> {
    let mut conn = db()?;
    let tx = conn.transaction()?;
    if let Some(old_id) = tx
        .query_row(
            "SELECT workspace_id FROM accounts WHERE origin=? AND workspace=? AND workspace_id<>?",
            params![origin, ws, id],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
    {
        forget_workspace(&tx, origin, ws, old_id)?;
    }
    if tx
        .prepare("SELECT 1 FROM accounts WHERE workspace=? AND (origin<>? OR username<>?)")?
        .exists([ws, origin, user])?
    {
        return Err(Error::local(
            "workspace_in_use",
            "This workspace name is already associated with another account on this device.",
        ));
    }
    tx.execute(
        "INSERT OR IGNORE INTO setup(singleton,device) VALUES(1,?)",
        [Uuid::new_v4().to_string()],
    )?;
    let preferred = preferred
        || !tx
            .prepare("SELECT 1 FROM accounts WHERE preferred=1")?
            .exists([])?;
    if preferred {
        tx.execute("UPDATE accounts SET preferred=0", [])?;
    }
    tx.execute("INSERT INTO accounts(workspace,origin,username,owner,codex,claude,preferred,workspace_id)
          VALUES(?,?,?,?,?,?,?,?) ON CONFLICT(workspace) DO UPDATE SET
          owner=excluded.owner,codex=excluded.codex,claude=excluded.claude,preferred=max(preferred,excluded.preferred),
          workspace_id=coalesce(excluded.workspace_id,accounts.workspace_id)",
          params![ws,origin,user,defaults[0],defaults[1],defaults[2],preferred,id])?;
    tx.commit()?;
    Ok(())
}

pub fn remember_owner(path: &Path, info: &Value) -> Result<()> {
    let url = profile::load(path)?.url;
    let ws = info["workspace"]
        .as_str()
        .filter(|v| name(v))
        .ok_or_else(bad_response)?;
    let owner = info["owner"]
        .as_str()
        .filter(|v| name(v))
        .ok_or_else(bad_response)?;
    let first = !db()?
        .prepare("SELECT 1 FROM accounts WHERE preferred=1")?
        .exists([])?;
    remember(
        &url,
        ws,
        owner,
        info["workspace_id"].as_i64(),
        &[Some(private_path(path)?), None, None],
        first,
    )
}

pub fn owner_path(ws: Option<&str>) -> Result<PathBuf> {
    db()?
        .query_row(
            "SELECT owner FROM accounts WHERE owner IS NOT NULL AND
       (workspace=?1 OR (?1 IS NULL AND preferred=1))",
            [ws],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .map(PathBuf::from)
        .ok_or_else(|| {
            Error::local(
                "no_owner",
                "Select a configured workspace or supply its owner profile.",
            )
        })
}

pub fn workspace_for(url: &str, requested: Option<&str>) -> Result<Option<String>> {
    Ok(db()?
        .query_row(
            "SELECT workspace FROM accounts WHERE origin=?1 AND (workspace=?2 OR ?2 IS NULL)
        ORDER BY preferred DESC,workspace LIMIT 1",
            params![url, requested],
            |r| r.get(0),
        )
        .optional()?)
}

#[derive(Clone, PartialEq, Eq)]
pub struct Binding {
    pub host: Host,
    pub session: String,
    pub profile: PathBuf,
    pub generation: String,
    pub agent: String,
    origin: String,
    workspace: String,
    credential: String,
}
impl Binding {
    fn row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            host: if row.get::<_, String>(0)? == "codex" {
                Host::Codex
            } else {
                Host::Claude
            },
            session: row.get(1)?,
            profile: PathBuf::from(row.get::<_, String>(2)?),
            generation: row.get(3)?,
            agent: row.get(4)?,
            origin: row.get(5)?,
            workspace: row.get(6)?,
            credential: row.get(7)?,
        })
    }
    pub fn client(&self) -> Result<Client> {
        let client = profile::load(&self.profile)?;
        if client.url != self.origin || fingerprint(&json!(client.token)) != self.credential {
            return Err(wrong_identity());
        }
        Ok(client)
    }
    pub fn verify(&self, id: &Value) -> Result<()> {
        if id["workspace"] != self.workspace || id["agent"] != self.agent {
            return Err(wrong_identity());
        }
        Ok(())
    }
    pub fn state(&self, state: &str) -> Result<()> {
        let changed = db()?.execute(
            "UPDATE bindings SET state=? WHERE generation=? AND session IS NOT NULL",
            params![state, self.generation],
        )?;
        if changed == 0 {
            return Err(not_paired());
        }
        Ok(())
    }
    pub fn record(&self, mid: &str, tid: &str, seq: i64, desktop: bool) -> Result<()> {
        let changed = db()?.execute(
            "INSERT INTO notices(generation,mid,tid,seq,desktop_pending)
             SELECT generation,?,?,?,? FROM bindings WHERE generation=? AND session IS NOT NULL
             ON CONFLICT(generation,mid) DO UPDATE SET seq=excluded.seq",
            params![mid, tid, seq, desktop, self.generation],
        )?;
        if changed == 0 {
            return Err(not_paired());
        }
        Ok(())
    }
}

/// The desktop host confirms queue acceptance separately from reading or answering mail.
pub fn desktop_next(accepted: &[String]) -> Result<Value> {
    let session = Host::Claude.session(None)?;
    let mut conn = db()?;
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    match accepted {
        [] => {}
        [generation, mid] if canonical_id(generation) && canonical_id(mid) => {
            tx.execute(
                "UPDATE notices SET desktop_pending=0 WHERE mid=? AND generation=? AND generation IN
                 (SELECT generation FROM bindings WHERE host='claude' AND session=?)",
                params![mid, generation, session],
            )?;
        }
        _ => return Err(Error::invalid("desktop delivery receipt")),
    }
    let next: Option<(String, String)> = tx
        .query_row(
            "SELECT generation,mid FROM notices JOIN bindings USING(generation)
         WHERE host='claude' AND session=? AND desktop_pending=1 ORDER BY seq LIMIT 1",
            [session],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    tx.commit()?;
    match next {
        Some((generation, mid)) if canonical_id(&generation) && canonical_id(&mid) => Ok(
            json!({"generation":generation, "message_id":mid, "prompt":receiver::paired_notice(&mid)}),
        ),
        Some(_) => Err(Error::invalid("desktop delivery ID")),
        None => Ok(Value::Null),
    }
}

fn wrong_identity() -> Error {
    Error::local(
        "wrong_identity",
        "The local profile no longer belongs to the paired agent. Check its address.",
    )
}
fn not_paired() -> Error {
    Error::local(
        "not_paired",
        "SuproWire is off in this chat. Ask to connect it here first.",
    )
}
const SELECT: &str = "SELECT host,session,profile,generation,agent,origin,workspace,credential FROM bindings WHERE session IS NOT NULL";

pub fn current(host: Host, meta: Option<&str>) -> Result<Binding> {
    let session = host.session(meta)?;
    db()?
        .query_row(
            &format!("{SELECT} AND host=? AND session=?"),
            params![host.key(), session],
            Binding::row,
        )
        .optional()?
        .ok_or_else(not_paired)
}

pub fn status() -> Result<Value> {
    let conn = db()?;
    let mut stmt = conn.prepare(
        "SELECT project,host,session,label,workspace,agent,origin,state,slot
        FROM bindings ORDER BY workspace,project,host,slot",
    )?;
    let dir = receiver::state_dir(None, None)?;
    let mut rows = stmt.query([])?;
    let mut items = Vec::new();
    while let Some(row) = rows.next()? {
        let host: String = row.get(1)?;
        let session: Option<String> = row.get(2)?;
        let var = if host == "codex" {
            "CODEX_THREAD_ID"
        } else {
            "CLAUDE_CODE_SESSION_ID"
        };
        let here = session.is_some() && env::var(var).ok() == session;
        let mut state: String = row.get(7)?;
        // The lifetime of the lock follows the process, including crashes. No heartbeat writes.
        if let Some(id) = session.as_deref()
            && matches!(state.as_str(), "online" | "connecting" | "reconnecting")
        {
            if !matches!(host.as_str(), "codex" | "claude") || !canonical_id(id) {
                return Err(Error::invalid("binding"));
            }
            let lock = files::receiver_file(&dir.join(format!("{host}-{id}.lock")))?;
            if lock.try_lock_shared().is_ok() {
                state = "waiting".into();
            }
        }
        items.push(json!({"project":row.get::<_,String>(0)?,"client":host,"session":session,
           "label":row.get::<_,String>(3)?,"workspace":row.get::<_,String>(4)?,"agent":row.get::<_,String>(5)?,
           "server":row.get::<_,String>(6)?,"state":state,"current":here,"slot":row.get::<_,String>(8)?}));
    }
    let accounts=conn.prepare("SELECT workspace,origin,username,preferred FROM accounts ORDER BY preferred DESC,workspace")?
        .query_map([],|r|Ok(json!({"workspace":r.get::<_,String>(0)?,"server":r.get::<_,String>(1)?,
            "owner":r.get::<_,String>(2)?,"default":r.get::<_,bool>(3)?})))?.collect::<rusqlite::Result<Vec<Value>>>()?;
    Ok(json!({"bindings":items,"accounts":accounts}))
}

async fn allocate(
    host: Host,
    root: &str,
    workspace: Option<&str>,
    slot: &str,
    custom: Option<&str>,
    team: bool,
) -> Result<String> {
    let conn = db()?;
    let (device, owner, first): (String, Option<String>, Option<String>) = conn
        .query_row(
            "SELECT device,a.owner,CASE ?1 WHEN 'codex' THEN a.codex ELSE a.claude END
         FROM accounts a CROSS JOIN setup WHERE a.workspace=?2 OR (?2 IS NULL AND a.preferred=1)",
            params![host.key(), workspace],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
        .ok_or_else(|| {
            Error::local(
                "setup",
                "Set up this workspace once on this machine or supply an agent --profile.",
            )
        })?;
    if !team
        && custom.is_none()
        && let Some(path) = first
        && !conn
            .prepare("SELECT 1 FROM bindings WHERE profile=?")?
            .exists([&path])?
    {
        let default = profile::load(Path::new(&path))?;
        match default.call("me", json!({})).await {
            Ok(_) => return Ok(path),
            Err(e) if e.code == "agent_deleted" => {}
            Err(e) => return Err(e),
        }
        conn.execute(
            "UPDATE accounts SET codex=CASE WHEN codex=?1 THEN NULL ELSE codex END,
             claude=CASE WHEN claude=?1 THEN NULL ELSE claude END
             WHERE origin=?2 AND (workspace=?3 OR (?3 IS NULL AND preferred=1))",
            params![path, default.url, workspace],
        )?;
    }
    let owner = owner.ok_or_else(|| Error::local(
        "profile_required",
        "Use a separate agent profile for this project or configure owner registration during setup.",
    ))?;
    let owner = Path::new(&owner);
    let account = profile::load(owner)?;
    // A device-specific suffix keeps two checkouts of the same repository independent.
    // The full path, machine identifier and local session IDs never leave the device.
    let suffix = fingerprint(&json!([device, root, workspace, host.key(), slot]));
    let default = if slot == "main" {
        format!("{}-{}", host.key(), &suffix[..10])
    } else {
        format!(
            "{}-{}-{}",
            host.key(),
            &slot[..slot.len().min(14)],
            &suffix[..9]
        )
    };
    let agent = custom.unwrap_or(&default);
    if !name(agent) {
        return Err(Error::invalid("agent name"));
    }
    let path = files::parent(owner)
        .join("agents")
        .join(format!("{agent}.json"));
    if path.try_exists()? {
        let saved = profile::load(&path)?;
        if saved.url != account.url {
            return Err(wrong_identity());
        }
        if let Err(e) = saved.call("me", json!({})).await {
            // A profile revoked by an older server can only report 401. The
            // owner directory must also confirm that the name is free.
            let retired = if e.code == "agent_deleted" {
                true
            } else if e.status == 401 {
                let directory = account.call("agents", json!({})).await?;
                !directory["agents"]
                    .as_array()
                    .ok_or_else(bad_response)?
                    .iter()
                    .any(|entry| {
                        entry["agent"]
                            .as_str()
                            .and_then(|s| s.split_once('/'))
                            .is_some_and(|(_, n)| n == agent)
                    })
            } else {
                false
            };
            if !retired {
                return Err(e);
            }
            // Only the installer-managed path can be replaced. Imported
            // profiles supplied with --profile are owned by their callers.
            std::fs::remove_file(&path)?;
        }
    }
    if !path.try_exists()? {
        profile::provision(
            &account,
            &path,
            "register",
            json!({"name":agent,"visibility":if team {"workspace"}else{"private"}}),
        )
        .await?;
    }
    private_path(&path)
}

#[derive(clap::Args, Default)]
pub struct Destination {
    #[arg(long)]
    pub client: Option<Host>,
    /// Choose a configured workspace.
    #[arg(long)]
    pub workspace: Option<String>,
    /// A named inbox in this project, e.g. coding, qa, marketing.
    #[arg(long)]
    pub slot: Option<String>,
    /// Make a newly registered address visible to other team members.
    #[arg(long)]
    pub team: bool,
    /// Choose a new agent name instead of the generated one.
    #[arg(long, conflicts_with = "profile")]
    pub name: Option<String>,
    /// Local display name for the receiving chat.
    #[arg(long)]
    pub label: Option<String>,
    /// Move only the selected destination from another chat.
    #[arg(long)]
    pub replace: bool,
}

pub async fn connect(opts: Destination, provided: Option<&Path>) -> Result<Value> {
    connect_from(opts, provided.map_or(Source::Account, Source::Profile)).await
}

#[derive(Clone, Copy)]
pub(crate) enum Source<'a> {
    Account,
    Profile(&'a Path),
    Device(&'a crate::device::Link),
}

pub(crate) async fn connect_from(opts: Destination, source: Source<'_>) -> Result<Value> {
    let host = Host::detect(opts.client)?;
    let custom = opts.name.as_deref();
    let label = opts.label.as_deref();
    let replace = opts.replace;
    let session = host.session(None)?;
    let project = project()?;
    let root = path_str(&project)?;
    if label.is_some_and(|s| s.is_empty() || s.len() > 120 || s.chars().any(char::is_control)) {
        return Err(Error::invalid("label"));
    }
    let _guard = receiver::lock(&receiver::state_dir(None, None)?.join("pairing.lock"))?;
    if matches!(source, Source::Account) {
        restore_defaults().await?;
    }
    let mut conn = db()?;
    let here: Option<(String, String)> = conn
        .query_row(
            "SELECT workspace,slot FROM bindings WHERE host=? AND session=?",
            params![host.key(), session],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let slot = opts
        .slot
        .as_deref()
        .or_else(|| here.as_ref().map(|p| p.1.as_str()))
        .or_else(|| match source {
            Source::Device(link) => link.agent.split_once('/').map(|(_, n)| n),
            _ => None,
        })
        .unwrap_or("main");
    if !name(slot) || opts.workspace.as_deref().is_some_and(|s| !name(s)) {
        return Err(Error::invalid("workspace or slot"));
    }
    let mut selected = opts
        .workspace
        .or_else(|| here.as_ref().map(|p| p.0.clone()));
    if selected.is_none() && matches!(source, Source::Account) {
        selected = conn
            .query_row(
                "SELECT workspace FROM accounts WHERE preferred=1",
                [],
                |r| r.get(0),
            )
            .optional()?;
    }
    if selected.is_none()
        && let Source::Profile(path) = source
    {
        let id = profile::load(path)?
            .call("suprowire_identity", json!({}))
            .await?;
        selected = Some(
            id["workspace"]
                .as_str()
                .filter(|s| name(s))
                .ok_or_else(bad_response)?
                .into(),
        );
    }
    struct Prior {
        path: String,
        session: Option<String>,
        label: String,
        agent: String,
        origin: String,
        workspace: String,
        generation: String,
        credential: String,
    }
    let mut prior = conn
        .query_row(
            "SELECT profile,session,label,agent,origin,workspace,generation,credential FROM bindings
         WHERE project=? AND host=? AND workspace=? AND slot=?",
            params![root, host.key(), selected, slot],
            |r| {
                Ok(Prior {
                    path: r.get(0)?,
                    session: r.get(1)?,
                    label: r.get(2)?,
                    agent: r.get(3)?,
                    origin: r.get(4)?,
                    workspace: r.get(5)?,
                    generation: r.get(6)?,
                    credential: r.get(7)?,
                })
            },
        )
        .optional()?;
    // A disconnected slot may have been deleted on another computer while
    // its receiver was closed. Only an explicit connect can register it again.
    let mut retired_name = None;
    if let Some(p) = &prior
        && let Ok(saved) = profile::load(Path::new(&p.path))
        && saved.url == p.origin
        && fingerprint(&json!(saved.token)) == p.credential
        && matches!(saved.call("me",json!({})).await, Err(e) if e.code=="agent_deleted")
    {
        let tx = conn.transaction()?;
        forget_generation(&tx, &p.generation)?;
        tx.commit()?;
        retired_name = p.agent.split_once('/').map(|(_, n)| n.to_owned());
        prior = None;
    }
    if conn
        .prepare("SELECT 1 FROM bindings WHERE host=? AND session=? AND (project<>? OR slot<>? OR workspace<>?)")?
        .exists(params![host.key(),session,root,slot,selected])?
    {
        return Err(Error::local(
            "wrong_project",
            "This chat already receives another destination. Use a separate chat for each named inbox.",
        ));
    }
    if prior
        .as_ref()
        .and_then(|p| p.session.as_ref())
        .is_some_and(|s| s != &session)
        && !replace
    {
        return Err(Error::local(
            "already_paired",
            "This inbox already has a chat. Choose another --slot or request --replace to move this inbox here.",
        ));
    }
    let check_destination = |origin: &str, workspace: &str, agent: &str| -> Result<()> {
        if prior
            .as_ref()
            .is_some_and(|p| p.agent != agent || p.origin != origin || p.workspace != workspace)
            || selected.as_deref().is_some_and(|s| s != workspace)
            || custom.is_some_and(|s| agent.split_once('/').map(|(_, n)| n) != Some(s))
        {
            return Err(wrong_identity());
        }
        if conn
            .prepare(
                "SELECT 1 FROM bindings WHERE origin=? AND workspace=? AND agent=?
            AND (project<>? OR host<>? OR slot<>?)",
            )?
            .exists(params![origin, workspace, agent, root, host.key(), slot])?
        {
            return Err(Error::local(
                "address_taken",
                "This address belongs to another destination. Use a distinct agent for each endpoint.",
            ));
        }
        Ok(())
    };
    let path = match (source, prior.as_ref()) {
        (Source::Profile(path), _) => private_path(path)?,
        (Source::Device(link), prior) => {
            // While holding the pairing lock, reject any collision before rotating the remote key.
            check_destination(&link.client.url, &link.workspace, &link.agent)?;
            private_path(
                &link
                    .redeem(host, &session, prior.map(|p| p.path.as_str()))
                    .await?,
            )?
        }
        (Source::Account, Some(p)) => p.path.clone(),
        (Source::Account, None) => {
            allocate(
                host,
                root,
                selected.as_deref(),
                slot,
                custom.or(retired_name.as_deref()),
                opts.team,
            )
            .await?
        }
    };
    let client = profile::load(Path::new(&path))?;
    let identity = client.call("suprowire_identity", json!({})).await?;
    let workspace = identity["workspace"]
        .as_str()
        .filter(|s| name(s))
        .ok_or_else(bad_response)?;
    let agent = identity["agent"]
        .as_str()
        .filter(|s| address(s))
        .ok_or_else(bad_response)?;
    check_destination(&client.url, workspace, agent)?;
    if let Source::Device(link) = source
        && (link.workspace != workspace || link.agent != agent)
    {
        return Err(wrong_identity());
    }
    if opts.team && identity["visibility"] == "private" {
        return Err(Error::local(
            "private_agent",
            "This address already exists and is private. Change its visibility explicitly with the workspace command.",
        ));
    }
    let label = label
        .or_else(|| prior.as_ref().map(|p| p.label.as_str()))
        .unwrap_or("");
    let tx = conn.transaction()?;
    tx.execute("INSERT INTO bindings(project,host,session,label,profile,origin,workspace,agent,generation,credential,state,slot,workspace_id)
        VALUES(?,?,?,?,?,?,?,?,?,?,'waiting',?,?) ON CONFLICT(project,host,workspace,slot) DO UPDATE SET
        session=excluded.session,label=excluded.label,profile=excluded.profile,credential=excluded.credential,
        workspace_id=coalesce(excluded.workspace_id,bindings.workspace_id),
        generation=CASE WHEN session=excluded.session AND profile=excluded.profile AND credential=excluded.credential THEN generation ELSE excluded.generation END,
        state=CASE WHEN session=excluded.session AND profile=excluded.profile AND credential=excluded.credential THEN state ELSE 'waiting' END",
        params![root,host.key(),session,label,path,client.url,workspace,agent,Uuid::new_v4().to_string(),fingerprint(&json!(client.token)),slot,identity["workspace_id"].as_i64()])?;
    tx.execute("DELETE FROM notices WHERE generation NOT IN (SELECT generation FROM bindings) AND (answered IS NULL OR answered<unixepoch()-600)",[])?;
    tx.commit()?;
    Ok(
        json!({"project":root,"client":host.key(),"session":session,"agent":agent,"workspace":workspace,"label":label,"slot":slot,"enabled":true}),
    )
}

pub fn disconnect(host: Host) -> Result<Value> {
    let session = host.session(None)?;
    let _guard = receiver::lock(&receiver::state_dir(None, None)?.join("pairing.lock"))?;
    let n = db()?.execute(
        "UPDATE bindings SET session=NULL,state='off',generation=? WHERE host=? AND session=?",
        params![Uuid::new_v4().to_string(), host.key(), session],
    )?;
    Ok(json!({"enabled":false,"changed":n>0,"client":host.key(),"session":session}))
}

fn forget_generation(conn: &Connection, generation: &str) -> Result<()> {
    conn.execute(
        "UPDATE accounts SET
           codex=CASE WHEN codex=b.profile THEN NULL ELSE codex END,
           claude=CASE WHEN claude=b.profile THEN NULL ELSE claude END
         FROM bindings b WHERE b.generation=? AND accounts.origin=b.origin AND accounts.workspace=b.workspace",
        [generation],
    )?;
    conn.execute("DELETE FROM notices WHERE generation=?", [generation])?;
    conn.execute("DELETE FROM bindings WHERE generation=?", [generation])?;
    Ok(())
}

fn forget_workspace(conn: &Connection, origin: &str, ws: &str, id: i64) -> Result<()> {
    // NULL belongs to local state from before workspace IDs were supported.
    let target = "origin=?1 AND workspace=?2 AND (workspace_id=?3 OR workspace_id IS NULL)";
    let bindings = format!("SELECT generation FROM bindings WHERE {target}");
    conn.execute(
        &format!("DELETE FROM notices WHERE generation IN ({bindings})"),
        params![origin, ws, id],
    )?;
    for table in ["bindings", "address_deletions"] {
        conn.execute(
            &format!("DELETE FROM {table} WHERE {target}"),
            params![origin, ws, id],
        )?;
    }
    if conn
        .prepare("SELECT 1 FROM pragma_table_info('setup') WHERE name='owner'")?
        .exists([])?
    {
        conn.execute(&format!("UPDATE setup SET owner=NULL,codex=NULL,claude=NULL WHERE EXISTS
            (SELECT 1 FROM accounts a WHERE {target} AND (a.owner=setup.owner OR a.codex=setup.codex OR a.claude=setup.claude))"),
            params![origin,ws,id])?;
    }
    if conn.execute(
        &format!("DELETE FROM accounts WHERE {target}"),
        params![origin, ws, id],
    )? > 0
    {
        conn.execute("UPDATE accounts SET preferred=1 WHERE NOT EXISTS (SELECT 1 FROM accounts WHERE preferred=1)
            AND workspace=(SELECT workspace FROM accounts ORDER BY owner IS NULL,workspace LIMIT 1)", [])?;
    }
    Ok(())
}

pub async fn delete_workspace(client: &Client, ws: &str) -> Result<Value> {
    if !name(ws) {
        return Err(Error::invalid("workspace"));
    }
    let _guard = receiver::lock(&receiver::state_dir(None, None)?.join("pairing.lock"))?;
    let mut conn = db()?;
    let scope = [client.url.as_str(), ws];
    let pending = conn
        .query_row(
            "SELECT workspace_id FROM workspace_deletions WHERE origin=? AND workspace=?",
            scope,
            |r| r.get::<_, i64>(0),
        )
        .optional()?;
    let id = if let Some(id) = pending {
        id
    } else {
        let local_ids = conn
            .prepare(
                "SELECT workspace_id FROM accounts WHERE origin=?1 AND workspace=?2
            UNION SELECT workspace_id FROM bindings WHERE origin=?1 AND workspace=?2",
            )?
            .query_map(scope, |r| r.get::<_, Option<i64>>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let directory = client.call("workspaces", json!({})).await?;
        let entries = directory["workspaces"]
            .as_array()
            .ok_or_else(bad_response)?;
        let Some(entry) = entries.iter().find(|row| row["workspace"] == ws) else {
            // The authorized directory has no live registration. Prune only the locally known incarnation.
            let tx = conn.transaction()?;
            for id in local_ids {
                forget_workspace(&tx, &client.url, ws, id.unwrap_or(0))?;
            }
            tx.commit()?;
            return Ok(json!({"workspace":ws,"deleted":true,"changed":false}));
        };
        let id = entry["workspace_id"]
            .as_i64()
            .filter(|id| *id > 0)
            .ok_or_else(|| {
                Error::local(
                    "server_upgrade_required",
                    "Upgrade the SuproWire server to 0.7.0 or later to delete workspaces.",
                )
            })?;
        conn.execute(
            "INSERT INTO workspace_deletions(origin,workspace,workspace_id) VALUES(?,?,?)",
            params![client.url, ws, id],
        )?;
        id
    };
    let result = match client
        .call(
            "delete_workspace",
            json!({"workspace":ws,"workspace_id":id}),
        )
        .await
    {
        Ok(v) => v,
        Err(mut e) => {
            if matches!(
                e.code.as_str(),
                "last_server_admin" | "forbidden" | "not_found"
            ) {
                conn.execute(
                    "DELETE FROM workspace_deletions WHERE origin=? AND workspace=?",
                    scope,
                )?;
            }
            if e.code == "last_server_admin" {
                e.message = "This workspace contains the last active server administrator. Keep a server administrator in another workspace before deleting it.".into();
            }
            return Err(e);
        }
    };
    if result["workspace"] != ws
        || result["workspace_id"] != id
        || result["deleted"] != true
        || !result["changed"].is_boolean()
    {
        return Err(bad_response());
    }
    let tx = conn.transaction()?;
    forget_workspace(&tx, &client.url, ws, id)?;
    tx.execute(
        "DELETE FROM workspace_deletions WHERE origin=? AND workspace=?",
        scope,
    )?;
    tx.commit()?;
    Ok(result)
}

pub async fn delete_address(client: &Client, agent: &str) -> Result<Value> {
    if !address(agent) {
        return Err(Error::invalid("full address (owner/name)"));
    }
    let (owner, name) = agent.split_once('/').unwrap();
    let identity = client.call("me", json!({})).await?;
    if identity["owner"] != owner || !matches!(identity["role"].as_str(), Some("admin" | "member"))
    {
        return Err(Error::new(
            403,
            "forbidden",
            "Select an address belonging to this owner.",
        ));
    }
    let ws = identity["workspace"]
        .as_str()
        .filter(|w| suprowire::name(w))
        .ok_or_else(bad_response)?;
    let _guard = receiver::lock(&receiver::state_dir(None, None)?.join("pairing.lock"))?;
    let mut conn = db()?;
    let target = [&client.url[..], ws, agent];
    let pending = conn.query_row(
        "SELECT agent_id,generation FROM address_deletions WHERE origin=? AND workspace=? AND agent=?",
        target, |r| Ok((r.get::<_,i64>(0)?,r.get::<_,Option<String>>(1)?)),
    ).optional()?;
    let (id, generation) = if let Some(pending) = pending {
        pending
    } else {
        let entries = client.call("agents", json!({})).await?;
        let entries = entries["agents"].as_array().ok_or_else(bad_response)?;
        let generation: Option<String> = conn
            .query_row(
                "SELECT generation FROM bindings WHERE origin=? AND workspace=? AND agent=?",
                target,
                |r| r.get(0),
            )
            .optional()?;
        let Some(entry) = entries.iter().find(|row| row["agent"] == agent) else {
            if let Some(gen_id) = &generation {
                let tx = conn.transaction()?;
                forget_generation(&tx, gen_id)?;
                tx.commit()?;
            }
            return Ok(json!({"workspace":ws,"agent":agent,"deleted":true,"changed":false}));
        };
        let id = entry["agent_id"]
            .as_i64()
            .filter(|id| *id > 0)
            .ok_or_else(|| {
                Error::local(
                    "server_upgrade_required",
                    "Upgrade the SuproWire server to 0.6.0 or later to delete addresses.",
                )
            })?;
        // Persist the target before the request. A retry cannot delete a new
        // registration with the same name or remove a newly paired local chat.
        conn.execute(
            "INSERT INTO address_deletions(origin,workspace,agent,agent_id,generation,workspace_id) VALUES(?,?,?,?,?,?)",
            params![client.url, ws, agent, id, generation,identity["workspace_id"].as_i64()],
        )?;
        (id, generation)
    };
    let result = client
        .call("delete_agent", json!({"name":name,"agent_id":id}))
        .await?;
    if result["workspace"] != ws
        || result["agent"] != agent
        || result["agent_id"] != id
        || result["deleted"] != true
    {
        return Err(bad_response());
    }
    let tx = conn.transaction()?;
    if let Some(gen_id) = generation {
        forget_generation(&tx, &gen_id)?;
    }
    tx.execute(
        "DELETE FROM address_deletions WHERE origin=? AND workspace=? AND agent=?",
        target,
    )?;
    tx.commit()?;
    Ok(result)
}

// The agent never chooses a recipient, credential, conversation or retry key for an automatic reply.
pub enum Action<'a> {
    Read,
    Answer(Option<&'a str>),
}
pub async fn handle(binding: &Binding, mid: &str, action: Action<'_>) -> Result<Value> {
    if !canonical_id(mid) {
        return Err(Error::invalid("message ID"));
    }
    let _guard = if matches!(action, Action::Answer(_)) {
        Some(receiver::lock(
            &receiver::state_dir(None, None)?.join(format!("reply-{}.lock", binding.session)),
        )?)
    } else {
        None
    };
    let (tid, seq): (String, i64) = db()?
        .query_row(
            "SELECT tid,seq FROM notices JOIN bindings USING(generation)
        WHERE generation=? AND mid=? AND session IS NOT NULL",
            params![binding.generation, mid],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .ok_or_else(not_paired)?;
    let client = binding.client()?;
    let result = client
        .call(
            "suprowire_inbox",
            json!({"after":(seq-1).to_string(),"limit":1}),
        )
        .await?;
    let message = &result["messages"][0];
    if message["id"] != mid || message["thread_id"] != tid || message["recipient"] != binding.agent
    {
        return Err(wrong_identity());
    }
    if message["read_at"].is_string() {
        return Ok(json!({"already_read":true,"message_id":mid}));
    }
    if message.get("read_at") != Some(&Value::Null) {
        return Err(bad_response());
    }
    let conn = db()?;
    if !conn
        .prepare("SELECT 1 FROM bindings WHERE generation=?")?
        .exists([&binding.generation])?
    {
        return Err(not_paired());
    }
    let Action::Answer(body) = action else {
        return Ok(json!({"message":message}));
    };
    if body.is_some_and(|s| s.trim().is_empty() || s.contains('\0') || s.chars().count() > 16000) {
        return Err(Error::invalid("body"));
    }
    if let Some(text) = body {
        // Count reservations atomically. A retry of the same message consumes no extra slot.
        if conn.execute("UPDATE notices SET answered=coalesce(answered,unixepoch()) WHERE generation=? AND mid=?
            AND (answered IS NOT NULL OR (SELECT count(*) FROM notices WHERE tid=? AND answered>unixepoch()-600)<6)",
            params![binding.generation,mid,tid])?==0 {
            return Err(Error::local("loop_guard","Six automatic replies in this conversation in ten minutes. Leave this message unread for human review."))
        }
        client
            .call(
                "suprowire_reply",
                json!({"thread_id":tid,"body":text,"idempotency_key":format!("auto-{mid}")}),
            )
            .await?;
    }
    let ack = client
        .call("suprowire_acknowledge", json!({"message_id":mid}))
        .await?;
    Ok(json!({"message_id":mid,"read_at":ack["read_at"],"replied":body.is_some()}))
}

// One supervisor per machine for Codex. Claude starts a monitor in each interactive
// session. An unpaired session never opens a profile or a network connection.
pub async fn supervise(host: Host, desktop: bool) -> Result<()> {
    use std::collections::HashMap;
    use tokio::{
        task::JoinHandle,
        time::{interval, sleep},
    };
    let session = if host == Host::Claude {
        Some(host.session(None)?)
    } else {
        None
    };
    let conn = db()?;
    let _guard = if host == Host::Codex {
        Some(receiver::lock(
            &receiver::state_dir(None, None)?.join("daemon.lock"),
        )?)
    } else {
        None
    };
    let mut tasks: HashMap<String, JoinHandle<()>> = HashMap::new();
    let mut tick = interval(Duration::from_secs(1));
    loop {
        tick.tick().await;
        let mut stmt = conn.prepare_cached(&format!(
            "{SELECT} AND host=?1 AND (?2 IS NULL OR session=?2)"
        ))?;
        let rows = stmt
            .query_map(params![host.key(), session], Binding::row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        // A moved address must release the old ledger and socket before its
        // replacement attempts to claim them, even on a single-threaded runtime.
        let retired: Vec<_> = tasks
            .extract_if(|generation, task| {
                task.is_finished() || !rows.iter().any(|b| &b.generation == generation)
            })
            .collect();
        for (_, task) in retired {
            task.abort();
            let _ = task.await;
        }
        for binding in rows {
            tasks.entry(binding.generation.clone()).or_insert_with(|| {
                tokio::spawn(async move {
                    if let Err(e) = receiver::paired(&binding, desktop).await {
                        if e.status == 410 && retire_binding(&binding, &e).await.is_ok() {
                            return;
                        }
                        if e.code != "in_use" {
                            let _ = binding.state(&e.code);
                        }
                        eprintln!("SuproWire {}: {}", binding.agent, e);
                        // A previous Claude monitor or the server may still be releasing a socket.
                        let retry = if e.code == "in_use" || e.status == 409 {
                            1
                        } else {
                            10
                        };
                        sleep(Duration::from_secs(retry)).await;
                    }
                })
            });
        }
    }
}

async fn retire_binding(binding: &Binding, error: &Error) -> Result<()> {
    // A proxy can return an HTTP 410 on a WebSocket handshake. Confirm the
    // SuproWire error with the same credential before removing any local state.
    let retired = |e: &Error| matches!(e.code.as_str(), "agent_deleted" | "agent_transferred");
    if !retired(error)
        && !matches!(binding.client()?.call("me",json!({})).await, Err(e) if retired(&e))
    {
        return Err(bad_response());
    }
    let mut conn = db()?;
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    forget_generation(&tx, &binding.generation)?;
    tx.commit()?;
    Ok(())
}
