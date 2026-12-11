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
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    conn.busy_timeout(Duration::from_secs(3))?;
    conn.execute_batch(
        "PRAGMA trusted_schema=OFF;
        CREATE TABLE IF NOT EXISTS setup (
          singleton INTEGER PRIMARY KEY CHECK(singleton=1), device TEXT NOT NULL,
          owner TEXT, codex TEXT, claude TEXT);
        CREATE TABLE IF NOT EXISTS bindings (
          project TEXT NOT NULL, host TEXT NOT NULL, session TEXT, label TEXT NOT NULL,
          profile TEXT NOT NULL, origin TEXT NOT NULL, workspace TEXT NOT NULL, agent TEXT NOT NULL,
          generation TEXT NOT NULL UNIQUE, state TEXT NOT NULL, credential TEXT NOT NULL,
          PRIMARY KEY(project,host), UNIQUE(host,session), UNIQUE(origin,workspace,agent));
        CREATE TABLE IF NOT EXISTS notices (
          generation TEXT NOT NULL, mid TEXT NOT NULL, tid TEXT NOT NULL, seq INTEGER NOT NULL,
          answered INTEGER, PRIMARY KEY(generation,mid));
        CREATE INDEX IF NOT EXISTS bursts ON notices(tid,answered);",
    )?;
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

pub async fn setup(
    owner: Option<&Path>,
    codex: Option<&Path>,
    claude: Option<&Path>,
) -> Result<Value> {
    if owner.is_none() && codex.is_none() && claude.is_none() {
        return Err(Error::invalid("setup (provide an owner or agent profile)"));
    }
    let mut defaults = Vec::new();
    for (kind, path) in [("owner", owner), ("codex", codex), ("claude", claude)] {
        let Some(path) = path else {
            defaults.push(None);
            continue;
        };
        let path = private_path(path)?;
        let identity = profile::load(Path::new(&path))?
            .call("me", json!({}))
            .await?;
        if !matches!(
            (kind, identity["role"].as_str()),
            ("owner", Some("admin" | "member")) | ("codex" | "claude", Some("agent"))
        ) {
            return Err(Error::invalid(format!("{kind} profile").as_str()));
        }
        defaults.push(Some(path));
    }
    let conn = db()?;
    conn.execute(
        "INSERT INTO setup VALUES(1,?,?,?,?) ON CONFLICT(singleton) DO UPDATE SET
        owner=excluded.owner,codex=excluded.codex,claude=excluded.claude",
        params![
            Uuid::new_v4().to_string(),
            defaults[0],
            defaults[1],
            defaults[2]
        ],
    )?;
    Ok(
        json!({"automatic_registration":owner.is_some(),"codex_profile":codex.is_some(),"claude_profile":claude.is_some()}),
    )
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
    pub fn record(&self, mid: &str, tid: &str, seq: i64) -> Result<()> {
        let changed = db()?.execute(
            "INSERT INTO notices(generation,mid,tid,seq)
             SELECT generation,?,?,? FROM bindings WHERE generation=? AND session IS NOT NULL
             ON CONFLICT(generation,mid) DO UPDATE SET seq=excluded.seq",
            params![mid, tid, seq, self.generation],
        )?;
        if changed == 0 {
            return Err(not_paired());
        }
        Ok(())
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
        "SELECT project,host,session,label,workspace,agent,origin,state
        FROM bindings ORDER BY project,host",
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
           "server":row.get::<_,String>(6)?,"state":state,"current":here}));
    }
    Ok(json!({"bindings":items}))
}

async fn allocate(host: Host, root: &str, custom: Option<&str>) -> Result<String> {
    let conn = db()?;
    let (device,owner,first):(String,Option<String>,Option<String>)=conn.query_row(
        "SELECT device,owner,CASE ? WHEN 'codex' THEN codex ELSE claude END FROM setup WHERE singleton=1",
        [host.key()], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?
        .ok_or_else(||Error::local("setup","Run SuproWire setup once on this machine or supply an agent --profile."))?;
    if custom.is_none()
        && let Some(path) = first
        && !conn
            .prepare("SELECT 1 FROM bindings WHERE profile=?")?
            .exists([&path])?
    {
        return Ok(path);
    }
    let owner = owner.ok_or_else(|| Error::local(
        "profile_required",
        "Use a separate agent profile for this project or configure owner registration during setup.",
    ))?;
    let owner = Path::new(&owner);
    let account = profile::load(owner)?;
    // A device-specific suffix keeps two checkouts of the same repository independent.
    // The full path, machine identifier and local session IDs never leave the device.
    let suffix = fingerprint(&json!([device, root, host.key()]));
    let default = format!("{}-{}", host.key(), &suffix[..10]);
    let agent = custom.unwrap_or(&default);
    if !name(agent) {
        return Err(Error::invalid("agent name"));
    }
    let path = files::parent(owner)
        .join("agents")
        .join(format!("{agent}.json"));
    if !path.try_exists()? {
        profile::provision(
            &account,
            &path,
            "register",
            json!({"name":agent,"visibility":"private"}),
        )
        .await?;
    }
    private_path(&path)
}

pub async fn connect(
    host: Host,
    provided: Option<&Path>,
    custom: Option<&str>,
    label: Option<&str>,
    replace: bool,
) -> Result<Value> {
    let session = host.session(None)?;
    let project = project()?;
    let root = path_str(&project)?;
    if label.is_some_and(|s| s.is_empty() || s.len() > 120 || s.chars().any(char::is_control)) {
        return Err(Error::invalid("label"));
    }
    let _guard = receiver::lock(&receiver::state_dir(None, None)?.join("pairing.lock"))?;
    let mut conn = db()?;
    struct Prior {
        path: String,
        session: Option<String>,
        label: String,
        agent: String,
        origin: String,
        workspace: String,
    }
    let prior = conn
        .query_row(
            "SELECT profile,session,label,agent,origin,workspace FROM bindings
         WHERE project=? AND host=?",
            params![root, host.key()],
            |r| {
                Ok(Prior {
                    path: r.get(0)?,
                    session: r.get(1)?,
                    label: r.get(2)?,
                    agent: r.get(3)?,
                    origin: r.get(4)?,
                    workspace: r.get(5)?,
                })
            },
        )
        .optional()?;
    if conn
        .prepare("SELECT 1 FROM bindings WHERE host=? AND session=? AND project<>?")?
        .exists(params![host.key(), session, root])?
    {
        return Err(Error::local(
            "wrong_project",
            "This session is already connected to a different project.",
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
            "Another chat receives this project's messages. Check status and use --replace to move it here.",
        ));
    }
    let path = if let Some(path) = provided {
        private_path(path)?
    } else if let Some(p) = &prior {
        p.path.clone()
    } else {
        allocate(host, root, custom).await?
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
    if prior
        .as_ref()
        .is_some_and(|p| p.agent != agent || p.origin != client.url || p.workspace != workspace)
        || custom.is_some_and(|s| agent.split_once('/').map(|(_, n)| n) != Some(s))
    {
        return Err(wrong_identity());
    }
    if conn
        .prepare(
            "SELECT 1 FROM bindings WHERE origin=? AND workspace=? AND agent=?
        AND (project<>? OR host<>?)",
        )?
        .exists(params![client.url, workspace, agent, root, host.key()])?
    {
        return Err(Error::local(
            "address_taken",
            "This address belongs to another destination. Use a distinct agent for each endpoint.",
        ));
    }
    let label = label
        .or_else(|| prior.as_ref().map(|p| p.label.as_str()))
        .unwrap_or("");
    let tx = conn.transaction()?;
    tx.execute("INSERT INTO bindings(project,host,session,label,profile,origin,workspace,agent,generation,credential,state)
        VALUES(?,?,?,?,?,?,?,?,?,?,'waiting') ON CONFLICT(project,host) DO UPDATE SET
        session=excluded.session,label=excluded.label,profile=excluded.profile,credential=excluded.credential,
        generation=CASE WHEN session=excluded.session AND profile=excluded.profile AND credential=excluded.credential THEN generation ELSE excluded.generation END,
        state=CASE WHEN session=excluded.session AND profile=excluded.profile AND credential=excluded.credential THEN state ELSE 'waiting' END",
        params![root,host.key(),session,label,path,client.url,workspace,agent,Uuid::new_v4().to_string(),fingerprint(&json!(client.token))])?;
    tx.execute("DELETE FROM notices WHERE generation NOT IN (SELECT generation FROM bindings) AND (answered IS NULL OR answered<unixepoch()-600)",[])?;
    tx.commit()?;
    Ok(
        json!({"project":root,"client":host.key(),"session":session,"agent":agent,"workspace":workspace,"label":label,"enabled":true}),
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
pub async fn supervise(host: Host) -> Result<()> {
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
                    if let Err(e) = receiver::paired(&binding).await {
                        let _ = binding.state(&e.code);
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
