//! The network routes to an agent. Only this machine knows the local destination.
//! Store profile paths and opaque message IDs here, never keys or message bodies.
pub mod claude_cli;
pub mod desktop;
pub mod handoff;
pub mod notice;
mod projects;
#[cfg(test)]
mod tests;
pub mod wake;
pub mod work;
use crate::{
    client::{Client, bad_response},
    profile, receiver,
};
use clap::ValueEnum;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::{
    env,
    path::{Path, PathBuf},
    time::Duration,
};
use suprowire::{Address, Error, Result, canonical_id, files, fingerprint, name};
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

// Receivers, monitors, MCP servers and CLI calls share this file. With a
// rollback journal every reader blocks a writer, and a send can fail with
// SQLITE_BUSY. In WAL mode only writers wait for each other. Older clients
// read and write the same file transparently. The switch needs a moment
// without other connections; never wait for it, a later open tries again.
// WAL needs shared memory on one host. SUPROWIRE_SQLITE_JOURNAL=delete keeps
// a rollback journal, for example on a network file system.
// Some(false) only for a mode that SQLite reported. A busy file leaves the
// mode unknown, and a later open checks it again.
fn journal(conn: &Connection, wanted: &str) -> Option<bool> {
    let mode = || conn.query_row("PRAGMA journal_mode", [], |r| r.get::<_, String>(0));
    // rusqlite opens every connection with a five-second busy timeout.
    if conn.busy_timeout(Duration::ZERO).is_ok()
        && mode().is_ok_and(|mode| !mode.eq_ignore_ascii_case(wanted))
    {
        let _ = conn.query_row(&format!("PRAGMA journal_mode={wanted}"), [], |r| {
            r.get::<_, String>(0)
        });
    }
    mode().ok().map(|mode| mode.eq_ignore_ascii_case(wanted))
}

// Use the same host's journal policy for live vault readers. Without
// WAL, even read-only verification can wait behind a writer's fsync.
pub(crate) fn configure_reader(conn: &Connection) -> Result<()> {
    journal(conn, wanted_journal());
    conn.busy_timeout(Duration::from_secs(5))?;
    Ok(())
}

// An explicit rollback journal is a requirement, not a preference. Say once
// per process that it applies only after every client has closed the file.
fn require_journal(conn: &Connection, wanted: &str) {
    static WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if journal(conn, wanted) == Some(false)
        && wanted != "wal"
        && !WARNED.swap(true, std::sync::atomic::Ordering::Relaxed)
    {
        eprintln!(
            "SuproWire: bindings.db still uses WAL. SUPROWIRE_SQLITE_JOURNAL={wanted} applies once \
             every SuproWire client has closed it. Stop all clients and start them with this setting."
        );
    }
}

fn wanted_journal() -> &'static str {
    match std::env::var("SUPROWIRE_SQLITE_JOURNAL").as_deref() {
        Ok("delete") => "delete",
        _ => "wal",
    }
}

/// True for SQLite lock contention on a local database, never for a remote error.
pub(crate) fn busy(error: &Error) -> bool {
    error.sqlite.is_some_and(|sqlite| {
        matches!(
            sqlite.code,
            rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
        )
    })
}

pub(crate) const BUSY_RETRIES: [u64; 5] = [100, 250, 500, 1000, 2000];

/// Retry a purely local step while another process holds the database.
/// Never use this for a network request or a host submission.
pub(crate) async fn when_free<T>(step: impl FnMut() -> Result<T>) -> Result<T> {
    when_free_after(&BUSY_RETRIES, step).await
}

async fn when_free_after<T>(delays: &[u64], mut step: impl FnMut() -> Result<T>) -> Result<T> {
    retry(delays, busy, || std::future::ready(step())).await
}

/// Repeat a step after each delay while `again` matches its error. The
/// caller decides which failures leave nothing behind to repeat.
pub(crate) async fn retry<T, F, Fut>(
    delays: &[u64],
    again: impl Fn(&Error) -> bool,
    mut step: F,
) -> Result<T>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T>>,
{
    for delay in delays {
        match step().await {
            Err(error) if again(&error) => {
                tokio::time::sleep(Duration::from_millis(*delay)).await;
            }
            other => return other,
        }
    }
    step().await
}

/// 3.0 baseline. Older databases convert once, from 2.4 only.
const SCHEMA: i64 = 8;

pub(crate) fn db() -> Result<Connection> {
    let path = receiver::state_dir(None)?.join("bindings.db");
    let mut conn = files::database(&path, files::Database::Receiver)?;
    require_journal(&conn, wanted_journal());
    conn.busy_timeout(Duration::from_secs(3))?;
    conn.execute_batch("PRAGMA trusted_schema=OFF;")?;
    if conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? != SCHEMA {
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        match tx.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? {
            0 => {
                tx.execute_batch(include_str!("pairing.sql"))?;
                tx.execute_batch(include_str!("accounts.sql"))?;
                tx.execute_batch(include_str!("bindings.sql"))?;
            }
            // The one conversion: a 2.4 client. Its reply-only mailboxes for
            // automatic senders have no chat in 3.0.
            7 => {
                if !tx
                    .prepare(
                        "SELECT 1 FROM pragma_table_info('bindings') WHERE name='creation_type'",
                    )?
                    .exists([])?
                {
                    tx.execute_batch(
                        "ALTER TABLE bindings ADD COLUMN creation_type TEXT
                         CHECK (creation_type IN ('manual','generated','automatic'));",
                    )?;
                }
                let exists = |name: &str| {
                    tx.prepare("SELECT 1 FROM sqlite_schema WHERE name=?")?
                        .exists([name])
                };
                // Disconnected bindings have no session either. Keep them.
                if exists("work_senders")? {
                    tx.execute_batch(
                        "DELETE FROM bindings WHERE session IS NULL
                         AND generation IN (SELECT generation FROM work_senders);",
                    )?;
                }
                // 3.0 notices use short decimal codes and start again at #1.
                // A chat may still hold the code of an unread 2.4 notice.
                tx.execute_batch("DROP TRIGGER IF EXISTS retire_notice_ref;")?;
                if exists("notice_refs")? {
                    tx.execute_batch(notice::LEGACY_CODES)?;
                }
                tx.execute_batch(
                    "DROP TABLE IF EXISTS notice_refs; DROP TABLE IF EXISTS notice_cursor;",
                )?;
            }
            SCHEMA => {}
            _ => {
                return Err(Error::local(
                    "incompatible_database",
                    "This pairing database predates SuproWire 2.4. Move it aside and connect again with 'suprowire connect'.",
                ));
            }
        }
        tx.execute_batch(&format!("PRAGMA user_version={SCHEMA};"))?;
        tx.commit()?;
    }
    // A pre-release 3.0 client required the submission ID, which Codex
    // reports only after it may have started the item. The table holds
    // only recent queue items, so recreate it.
    if conn
        .prepare_cached(
            "SELECT 1 FROM pragma_table_info('codex_submissions') WHERE name='submission' AND \"notnull\"",
        )?
        .exists([])?
    {
        conn.execute_batch("DROP TABLE codex_submissions")?;
    }
    // A pre-release 3.0 client kept no start time for a reply's attempts.
    // The table holds only the last minutes, so recreate it.
    if conn
        .prepare_cached("SELECT 1 FROM sqlite_schema WHERE name='reply_budget'")?
        .exists([])?
        && !conn
            .prepare_cached("SELECT 1 FROM pragma_table_info('reply_budget') WHERE name='held'")?
            .exists([])?
    {
        conn.execute_batch("DROP TABLE reply_budget")?;
    }
    for (marker, sql) in [
        ("chat_state", include_str!("chat.sql")),
        ("send_sources", include_str!("pairing/work.sql")),
        ("forget_work_projects", include_str!("pairing/projects.sql")),
        ("notice_refs", include_str!("pairing/notice.sql")),
        ("waiting_notices", include_str!("pairing/handoff.sql")),
        ("queue_receipts", include_str!("pairing/receipt.sql")),
        ("codex_submissions", include_str!("pairing/submissions.sql")),
        ("reply_budget", include_str!("pairing/replies.sql")),
        ("desktop_chats", include_str!("pairing/desktop_chats.sql")),
    ] {
        if !conn
            .prepare_cached("SELECT 1 FROM sqlite_schema WHERE name=?")?
            .exists([marker])?
        {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            tx.execute_batch(sql)?;
            tx.commit()?;
        }
    }
    Ok(conn)
}

// Do not block a runtime thread or report a duplicate receiver for a brief
// concurrent pairing change. A cancelled operation leaves no waiting lock task.
async fn change_lock(file: &str) -> Result<std::fs::File> {
    let guard = files::receiver_file(&receiver::state_dir(None)?.join(file))?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        match guard.try_lock() {
            Ok(()) => return Ok(guard),
            Err(std::fs::TryLockError::Error(e)) => return Err(e.into()),
            Err(std::fs::TryLockError::WouldBlock) => {
                if tokio::time::Instant::now() >= deadline {
                    return Err(Error::local(
                        "pairing_busy",
                        "Another address change is in progress. Try again when it finishes.",
                    ));
                }
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
        }
    }
}

pub(super) async fn pairing_lock() -> Result<std::fs::File> {
    change_lock("pairing.lock").await
}

pub(crate) fn project() -> Result<PathBuf> {
    let cwd = env::current_dir()?.canonicalize()?;
    // A home-directory dotfiles repo must not turn every project below it
    // into the same sender. Stop at the nearest checkout, including gitfiles
    // in worktrees and submodules. Only sender lookup expands this root.
    let home = env::home_dir().and_then(|path| path.canonicalize().ok());
    let root = cwd
        .ancestors()
        .take_while(|dir| Some(*dir) != home.as_deref())
        .find(|dir| dir.join(".git").exists())
        .filter(|dir| {
            let git = dir.join(".git");
            git.is_file() || git.join("HEAD").is_file()
        });
    Ok(root.unwrap_or(&cwd).to_owned())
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
            client.identity().to_owned(),
            identity["namespace"]
                .as_str()
                .filter(|v| name(v))
                .ok_or_else(bad_response)?
                .to_owned(),
            identity["owner"]
                .as_str()
                .filter(|v| name(v))
                .ok_or_else(bad_response)?
                .to_owned(),
            identity["namespace_id"].as_i64(),
        );
        if identity_key.as_ref().is_some_and(|prior| prior != &key) {
            return Err(Error::invalid(
                "profiles for the same server, namespace and user",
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
    let [owner, codex, claude] = remember(&origin, &ws, &user, id, &defaults, true, None)?;
    Ok(
        json!({"server":crate::cutover::endpoint(&origin),"namespace":ws,"owner":user,"owner_profile":owner,
        "codex_profile":codex,"claude_profile":claude}),
    )
}

fn remember(
    origin: &str,
    ws: &str,
    user: &str,
    id: Option<i64>,
    defaults: &[Option<String>],
    preferred: bool,
    restored: Option<&[Value]>,
) -> Result<[bool; 3]> {
    let mut conn = db()?;
    let tx = conn.transaction()?;
    if let Some(old_id) = tx
        .query_row(
            "SELECT namespace_id FROM accounts WHERE origin=? AND namespace=? AND namespace_id<>?",
            params![origin, ws, id],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
    {
        forget_namespace(&tx, origin, ws, old_id)?;
    }
    if tx
        .prepare("SELECT 1 FROM accounts WHERE namespace=? AND origin=? AND username<>?")?
        .exists([ws, origin, user])?
    {
        return Err(Error::local(
            "namespace_in_use",
            "This workspace name is already associated with another account on this computer.",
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
    // A partial setup keeps omitted profiles. Recovery invalidates all agent keys.
    let configured = tx.query_row(
        "INSERT INTO accounts(namespace,origin,username,owner,codex,claude,preferred,namespace_id)
          VALUES(?,?,?,?,?,?,?,?) ON CONFLICT(origin,namespace) DO UPDATE SET
          owner=coalesce(excluded.owner,accounts.owner),
          codex=CASE WHEN ?9 THEN NULL ELSE coalesce(excluded.codex,accounts.codex) END,
          claude=CASE WHEN ?9 THEN NULL ELSE coalesce(excluded.claude,accounts.claude) END,
          preferred=max(preferred,excluded.preferred),
          namespace_id=coalesce(excluded.namespace_id,accounts.namespace_id)
          RETURNING owner IS NOT NULL,codex IS NOT NULL,claude IS NOT NULL",
        params![
            ws,
            origin,
            user,
            defaults[0],
            defaults[1],
            defaults[2],
            preferred,
            id,
            restored.is_some()
        ],
        |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?]),
    )?;
    if let Some(agents) = restored {
        // Retain chat assignments but retire queued work for invalidated keys.
        // Supervisors pause until the owner selects each mailbox to reactivate.
        for agent in agents.iter().filter(|a| a["state"] == "disabled") {
            let address = agent["agent"].as_str().ok_or_else(bad_response)?;
            let agent_id = positive_id(agent, "agent_id")?;
            if !Address::parse(address).is_some_and(|a| a.namespace == ws && a.owner == user) {
                return Err(bad_response());
            }
            tx.execute(
                "DELETE FROM notices WHERE generation IN
                (SELECT generation FROM bindings WHERE origin=? AND agent=? AND agent_id=?)",
                params![origin, address, agent_id],
            )?;
            tx.execute("UPDATE bindings SET state='disabled',generation=? WHERE origin=? AND agent=? AND agent_id=?",
                params![Uuid::new_v4().to_string(),origin,address,agent_id])?;
        }
    }
    tx.commit()?;
    crate::activity::prune(&conn);
    Ok(configured)
}

pub fn check_recovery(origin: &str, namespace: &str, owner: &str, path: &Path) -> Result<()> {
    let conn = db()?;
    if conn
        .prepare("SELECT 1 FROM accounts WHERE namespace=? AND origin=? AND username<>?")?
        .exists([namespace, origin, owner])?
    {
        return Err(Error::local(
            "namespace_in_use",
            "A different local account already uses this workspace.",
        ));
    }
    if path.try_exists()?
        && conn
            .prepare("SELECT 1 FROM accounts WHERE owner=?")?
            .exists([private_path(path)?])?
    {
        return Err(Error::local(
            "invalid_invitation",
            "This recovery link was already used.",
        ));
    }
    Ok(())
}

pub fn restore_owner(
    path: &Path,
    info: &Value,
    agents: &[Value],
    host: Host,
    session: &str,
) -> Result<Option<String>> {
    save_owner(path, info, Some(agents))?;
    let url = profile::load(path)?.identity().to_owned();
    Ok(db()?
        .query_row(
            "SELECT agent FROM bindings WHERE host=? AND session=? AND origin=? AND namespace_id=?
         AND agent GLOB ?||'/*' AND state='disabled' AND project=?",
            params![
                host.key(),
                session,
                url,
                positive_id(info, "namespace_id")?,
                info["owner"].as_str().ok_or_else(bad_response)?,
                path_str(&project()?)?
            ],
            |r| r.get(0),
        )
        .optional()?)
}

pub fn remember_owner(path: &Path, info: &Value) -> Result<()> {
    save_owner(path, info, None)
}

fn save_owner(path: &Path, info: &Value, restored: Option<&[Value]>) -> Result<()> {
    let url = profile::load(path)?.identity().to_owned();
    let ws = info["namespace"]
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
        info["namespace_id"].as_i64(),
        &[Some(private_path(path)?), None, None],
        first,
        restored,
    )
    .map(|_| ())
}

// Even a full wire address is only unique within one server or Cloud
// organization. Never let SQLite choose between them by insertion order.
fn unique_origin(conn: &Connection, ws: &str) -> Result<Option<String>> {
    let mut stmt = conn.prepare(
        "SELECT origin FROM accounts WHERE namespace=?1 UNION
         SELECT origin FROM bindings WHERE namespace=?1 LIMIT 2",
    )?;
    let mut origins = stmt.query_map([ws], |row| row.get::<_, String>(0))?;
    let first = origins.next().transpose()?;
    if origins.next().transpose()?.is_some() {
        return Err(Error::local(
            "ambiguous_account",
            "Several organizations use this workspace name. Use a paired chat or select the endpoint from 'suprowire status --diagnostic' with --server.",
        ));
    }
    Ok(first)
}

pub fn owner_path_at(ws: Option<&str>, server: Option<&str>) -> Result<PathBuf> {
    let server = server.map(crate::cutover::setup_origin).transpose()?;
    owner_path_for(ws, server.as_deref())
}

pub(crate) fn owner_path_for(ws: Option<&str>, server: Option<&str>) -> Result<PathBuf> {
    let conn = db()?;
    let resolved = match (ws, server) {
        (Some(ws), None) => unique_origin(&conn, ws)?,
        _ => None,
    };
    conn.query_row(
        "SELECT owner FROM accounts WHERE owner IS NOT NULL AND
       (namespace=?1 OR (?1 IS NULL AND preferred=1)) AND ((?1 IS NULL AND ?2 IS NULL) OR origin=?2)",
        params![ws, server.or(resolved.as_deref())],
        |r| r.get::<_, String>(0),
    )
    .optional()?
    .map(PathBuf::from)
    .ok_or_else(|| {
        Error::local(
            "no_owner",
            "Select a configured workspace with --workspace or connect it with a setup prompt.",
        )
    })
}

fn server_namespace(
    conn: &Connection,
    url: &str,
    requested: Option<&str>,
) -> Result<Option<String>> {
    let mut statement = conn.prepare(
        "SELECT namespace,preferred FROM accounts WHERE origin=?1 AND (namespace=?2 OR ?2 IS NULL)
         ORDER BY preferred DESC LIMIT 2",
    )?;
    let mut choices = statement.query_map(params![url, requested], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?))
    })?;
    let Some((namespace, preferred)) = choices.next().transpose()? else {
        return Ok(None);
    };
    if let Some((_, second_preferred)) = choices.next().transpose()?
        && (!preferred || second_preferred)
    {
        return Err(Error::local(
            "ambiguous_account",
            "Several workspaces are configured on this server. Select one with --workspace.",
        ));
    }
    Ok(Some(namespace))
}

// A Cloud owner rename is explicit and scoped to the existing, locally
// pinned tenant. A display name, another server or a redirect is not proof.
fn confirms_owner_rename(origin: &str, previous: &str, info: &Value) -> bool {
    info["previous_owner"] == previous
        && name(previous)
        && crate::workspace::tenant(&crate::cutover::endpoint(origin)).is_ok()
}

pub(crate) fn verify_direct_source(
    conn: &Connection,
    client: &Client,
    expected: &crate::client::PairedSource,
) -> Result<()> {
    let current = work::by_generation(conn, &expected.generation)?;
    if current.session.is_empty()
        || current.agent != expected.address
        || current.origin != client.identity()
        || current.credential != fingerprint(&json!(client.token))
        || current.agent_id != expected.agent_id
    {
        return Err(wrong_identity());
    }
    Ok(())
}

#[derive(Clone, PartialEq, Eq)]
pub struct Binding {
    pub host: Host,
    pub session: String,
    pub profile: PathBuf,
    pub generation: String,
    pub agent: String,
    origin: String,
    namespace: String,
    credential: String,
    namespace_id: Option<i64>,
    agent_id: Option<i64>,
    pub(crate) paused: bool,
    reporting: bool,
}
impl Binding {
    pub(crate) fn activity_preference(&self) -> crate::activity::Preference {
        crate::activity::Preference::new(&self.origin, self.namespace_id, self.agent_id)
    }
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
            namespace: row.get(6)?,
            credential: row.get(7)?,
            namespace_id: row.get(8)?,
            agent_id: row.get(9)?,
            paused: row.get(10)?,
            reporting: row.get(11)?,
        })
    }
    pub fn client(&self) -> Result<Client> {
        let mut client = profile::load(&self.profile)?;
        if client.identity() != self.origin || fingerprint(&json!(client.token)) != self.credential
        {
            return Err(wrong_identity());
        }
        if !self.session.is_empty() {
            client.paired = Some(crate::client::PairedSource {
                address: self.agent.clone(),
                generation: self.generation.clone(),
                agent_id: self.agent_id,
            });
        }
        Ok(client)
    }
    pub fn access_client(&self) -> Result<Client> {
        let path = access_path(&self.generation)?;
        profile::pairing_key(&path, &self.origin)
    }
    // Publishing presence no longer takes the bindings write lock. Still
    // reject a retired or paused receiver before opening its socket.
    pub fn check_receiver(&self) -> Result<()> {
        if db()?
            .prepare(
                "SELECT 1 FROM bindings JOIN active_receivers USING(generation)
             LEFT JOIN chat_state USING(generation) WHERE generation=? AND host=? AND session=?
             AND coalesce(paused_until,0)<=unixepoch()",
            )?
            .exists(params![self.generation, self.host.key(), self.session])?
        {
            Ok(())
        } else {
            Err(stopped())
        }
    }
    /// Only the original credential and immutable IDs may follow a rename.
    /// Keep the generation, pending handoffs and host session intact.
    pub fn refresh(&self, identity: &Value) -> Result<()> {
        self.refresh_in(&mut db()?, identity)
    }

    fn refresh_in(&self, conn: &mut Connection, identity: &Value) -> Result<()> {
        let agent_id = positive_id(identity, "agent_id")?;
        let namespace_id = positive_id(identity, "namespace_id")?;
        let agent = identity["agent"].as_str().ok_or_else(bad_response)?;
        let address = Address::parse(agent).ok_or_else(bad_response)?;
        let prior = Address::parse(&self.agent).ok_or_else(wrong_identity)?;
        if identity["namespace"] != address.namespace
            || self.agent_id.is_some_and(|id| id != agent_id)
            || self.namespace_id.is_some_and(|id| id != namespace_id)
        {
            return Err(wrong_identity());
        }
        if address.owner != prior.owner {
            if self.agent_id.is_none()
                || self.namespace_id.is_none()
                || !confirms_owner_rename(&self.origin, prior.owner, identity)
            {
                return Err(wrong_identity());
            }
            // Recheck the file after the network round trip. A replacement
            // key or another profile must not inherit this chat.
            self.client()?;
        }
        let visibility = identity["visibility"]
            .as_str()
            .filter(|v| matches!(*v, "private" | "namespace"))
            .ok_or_else(bad_response)?;
        let creation = profile::creation_type(identity);
        if self.agent_id.is_some() && self.agent == agent && self.namespace == address.namespace {
            // Even an UPDATE matching zero rows requires SQLite's writer
            // lock. Keep the common, unchanged reconnect read-only.
            if conn
                .prepare(
                    "SELECT 1 FROM bindings WHERE generation=? AND credential=? AND visibility=?
                 AND (creation_type IS NOT NULL OR ? IS NULL)",
                )?
                .exists(params![
                    self.generation,
                    self.credential,
                    visibility,
                    creation
                ])?
            {
                return Ok(());
            }
            conn.execute(
                "UPDATE bindings SET visibility=?1,creation_type=coalesce(creation_type,?4)
                WHERE generation=?2 AND credential=?3 AND
                (visibility IS NOT ?1 OR (creation_type IS NULL AND ?4 IS NOT NULL))",
                params![visibility, self.generation, self.credential, creation],
            )?;
            return Ok(());
        }
        let tx = conn.transaction()?;
        if tx.execute(
            "UPDATE bindings SET namespace=?1,agent=?2,namespace_id=?3,agent_id=?4,visibility=?7,
            creation_type=coalesce(creation_type,?8)
            WHERE generation=?5 AND credential=?6 AND (agent_id IS NULL OR agent_id=?4)
            AND (namespace_id IS NULL OR namespace_id=?3)
            AND origin=?9 AND profile=?10 AND agent IN (?11,?2)
            AND (?12 OR (agent_id=?4 AND namespace_id=?3))",
            params![
                address.namespace,
                agent,
                namespace_id,
                agent_id,
                self.generation,
                self.credential,
                visibility,
                creation,
                self.origin,
                path_str(&self.profile)?,
                self.agent,
                address.owner == prior.owner
            ],
        )? != 1
        {
            return Err(wrong_identity());
        }
        tx.commit()?;
        Ok(())
    }
    pub fn route(&self, route: &str) -> Result<()> {
        let conn = db()?;
        // A fresh probe usually confirms the current route. Avoid contending
        // with actual deliveries for a writer in that case. An outstanding
        // queue receipt still needs the supersede_receipt_on_route trigger.
        if conn.prepare(
            "SELECT 1 FROM chat_state JOIN active_receivers USING(generation)
             WHERE generation=? AND route=? AND generation NOT IN (SELECT generation FROM queue_receipts)"
        )?.exists(params![self.generation, route])? {
            return Ok(());
        }
        self.set_route(&conn, route)
    }

    fn set_route(&self, conn: &Connection, route: &str) -> Result<()> {
        route_in(conn, &self.generation, route)
    }

    pub fn can_deliver(&self, mid: &str, host: Host, session: &str) -> Result<bool> {
        let conn = db()?;
        let stored =
            || {
                conn.query_row(
            "SELECT coalesce(n.paused_until,0)<=unixepoch() AND coalesce(h.acknowledged,0)=0
             AND n.host=?3 AND n.session=?4
             FROM notice_targets n LEFT JOIN notice_handoffs h USING(generation,mid,host,session)
             WHERE n.generation=?1 AND n.mid=?2",
            params![self.generation,mid,host.key(),session], |r| r.get::<_,bool>(0),
        ).optional()
            };
        if let Some(allowed) = stored()? {
            return Ok(allowed);
        }
        let publishing = notice::publishing(&conn, host, session, mid)?
            .is_some_and(|item| item.generation == self.generation);
        Ok(stored()?.unwrap_or(publishing))
    }

    pub fn confirmed(&self, mid: &str) -> Result<()> {
        db()?.execute(
            "INSERT OR IGNORE INTO pending_receipts
            SELECT generation,mid FROM notices JOIN bindings USING(generation)
            WHERE generation=? AND mid=?",
            params![self.generation, mid],
        )?;
        Ok(())
    }

    // Only the receipt is retried. Never requeue the host notice on a failed RPC.
    async fn report(&self) -> Result<()> {
        let client = self.client()?;
        let ids = db()?
            .prepare("SELECT mid FROM pending_receipts WHERE generation=? ORDER BY rowid LIMIT 50")?
            .query_map([&self.generation], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for id in ids {
            let receipt = client
                .call("suprowire_delivered", json!({"message_id":id}))
                .await?;
            if receipt["message_id"] != id || !receipt["delivered_at"].is_string() {
                return Err(bad_response());
            }
            db()?.execute(
                "DELETE FROM pending_receipts WHERE generation=? AND mid=?",
                params![self.generation, id],
            )?;
        }
        Ok(())
    }

    pub fn record(&self, mid: &str, tid: &str, seq: i64, desktop: bool) -> Result<()> {
        let changed = db()?.execute(
            "INSERT INTO notices(generation,mid,tid,seq,desktop_pending)
             SELECT generation,?,?,?,? FROM bindings LEFT JOIN chat_state USING(generation)
             WHERE generation=? AND generation IN active_receivers AND coalesce(paused_until,0)<=unixepoch()
             ON CONFLICT(generation,mid) DO UPDATE SET seq=excluded.seq",
            params![mid, tid, seq, desktop, self.generation],
        )?;
        if changed == 0 {
            return Err(stopped());
        }
        Ok(())
    }
}

pub fn stopped() -> Error {
    Error::local(
        "receiver_stopped",
        "This chat paused or changed while waiting for mail.",
    )
}

/// The desktop host confirms queue acceptance separately from reading or answering mail.
pub async fn desktop_next(accepted: &[String], ready: bool, blocked: bool) -> Result<Value> {
    let session = Host::Claude.session(None)?;
    let mut conn = db()?;
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if ready || blocked {
        tx.execute("INSERT INTO chat_state(generation,route)
            SELECT generation,? FROM bindings WHERE host='claude' AND session=?
            ON CONFLICT(generation) DO UPDATE SET route=excluded.route WHERE route IS NOT excluded.route",
            params![if blocked {"desktop_blocked"} else {"desktop_ready"},session])?;
    }
    if blocked {
        tx.commit()?;
        return Ok(Value::Null);
    }
    let mut decision = None;
    match accepted {
        [] => {}
        [generation,id] if generation=="attention" && canonical_id(id) => {
            decision=Some(id.as_str());
        }
        [generation, mid] if canonical_id(generation) && canonical_id(mid) => {
            if tx.execute(
                "UPDATE notices SET desktop_pending=0 WHERE mid=? AND generation=? AND desktop_pending=1 AND generation IN
                 (SELECT generation FROM notice_targets WHERE host='claude' AND session=? AND mid=?)",
                params![mid, generation, session,mid],
            )?==1 {
                tx.execute("INSERT OR IGNORE INTO pending_receipts VALUES(?,?)",params![generation,mid])?;
            }
        }
        _ => return Err(Error::invalid("desktop delivery receipt")),
    }
    let next = work::pending_claude(&tx, &session)?;
    tx.commit()?;
    let Some((generation, mid)) = next else {
        return crate::attention::desktop_next(&session, decision);
    };
    if decision.is_some() {
        // A failure in the optional local decision queue cannot block mail.
        let _ = crate::attention::desktop_next(&session, decision);
    }
    if !canonical_id(&generation) || !canonical_id(&mid) {
        return Err(Error::invalid("desktop delivery ID"));
    }
    let Some(prompt) = notice::pending(&generation, &mid, Host::Claude, &session, true).await?
    else {
        return Ok(Value::Null);
    };
    Ok(json!({"generation":generation, "message_id":mid, "prompt":prompt}))
}

fn positive_id(value: &Value, key: &str) -> Result<i64> {
    value[key]
        .as_i64()
        .filter(|id| *id > 0)
        .ok_or_else(bad_response)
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

fn route_in(conn: &Connection, generation: &str, route: &str) -> Result<()> {
    if conn.execute(
        "INSERT INTO chat_state(generation,route)
        SELECT generation,? FROM bindings WHERE generation=? AND generation IN active_receivers
        ON CONFLICT(generation) DO UPDATE SET route=excluded.route",
        params![route, generation],
    )? == 0
    {
        return Err(not_paired());
    }
    Ok(())
}
const SELECT_ALL: &str = "SELECT host,coalesce(session,''),profile,generation,agent,origin,namespace,credential,namespace_id,agent_id,
    coalesce(paused_until>unixepoch(),0),
    EXISTS(SELECT 1 FROM pending_receipts r WHERE r.generation=bindings.generation)
    FROM bindings LEFT JOIN chat_state USING(generation)";

fn access_path(generation: &str) -> Result<PathBuf> {
    Ok(receiver::state_dir(None)?
        .join("chat-keys")
        .join(format!("{}.json", suprowire::sha256(generation))))
}

/// The management CLI must use this exact active binding, even on a machine
/// which also has access to a more privileged owner account.
pub async fn current_access(host: Host) -> Result<Client> {
    let chat = current(host, None)?;
    let client = chat.confirm_access().await?;
    if current(host, None)?.generation != chat.generation {
        return Err(wrong_identity());
    }
    Ok(client)
}

impl Binding {
    async fn confirm_access(&self) -> Result<Client> {
        self.client()?;
        let path = access_path(&self.generation)?;
        if !path.try_exists()? {
            return Err(Error::local(
                "pairing_unavailable",
                "Let the updated receiver connect in this chat first.",
            ));
        }
        let client = profile::load(&path)?;
        if client.identity() != self.origin {
            return Err(wrong_identity());
        }
        let info = client.call("confirm_chat", json!({})).await?;
        if info["role"] != "chat"
            || Some(positive_id(&info, "agent_id")?) != self.agent_id
            || Some(positive_id(&info, "namespace_id")?) != self.namespace_id
            || info["agent"] != self.agent
        {
            return Err(wrong_identity());
        }
        Ok(client)
    }
}

/// Destroy the local key even on an offline disconnect. A subsequent socket
/// for a new generation also invalidates the previous grant on the server.
async fn forget_access(generation: &str, origin: &str) -> Result<bool> {
    let path = access_path(generation)?;
    if !path.try_exists()? {
        return Ok(true);
    }
    let saved = profile::load(&path)?;
    if saved.identity() != origin {
        return Err(wrong_identity());
    }
    std::fs::remove_file(path)?;
    Ok(matches!(tokio::time::timeout(Duration::from_secs(3),
        saved.call("forget_chat",json!({}))).await,Ok(Ok(ref v)) if v["forgotten"]==true))
}

pub fn current(host: Host, meta: Option<&str>) -> Result<Binding> {
    let session = host.session(meta)?;
    db()?
        .query_row(
            &format!("{SELECT_ALL} WHERE session IS NOT NULL AND host=? AND session=?"),
            params![host.key(), session],
            Binding::row,
        )
        .optional()?
        .ok_or_else(not_paired)
}

struct AccountSnapshot {
    origin: String,
    namespace: String,
    username: String,
    namespace_id: Option<i64>,
    path: String,
    owner_profile: bool,
}

impl AccountSnapshot {
    fn refresh(&self, conn: &Connection, client: &Client, info: &Value) -> Result<()> {
        let namespace = info["namespace"]
            .as_str()
            .filter(|v| name(v))
            .ok_or_else(bad_response)?;
        let id = positive_id(info, "namespace_id")?;
        let owner = info["owner"]
            .as_str()
            .filter(|v| name(v))
            .ok_or_else(bad_response)?;
        if client.identity() != self.origin || self.namespace_id.is_some_and(|p| p != id) {
            return Err(wrong_identity());
        }
        if owner != self.username {
            let role = info["role"].as_str();
            if self.namespace_id.is_none()
                || !confirms_owner_rename(&self.origin, &self.username, info)
                || !matches!(
                    (self.owner_profile, role),
                    (true, Some("admin" | "member")) | (false, Some("agent"))
                )
            {
                return Err(wrong_identity());
            }
            let current = profile::load(Path::new(&self.path))?;
            if current.identity() != self.origin || current.token != client.token {
                return Err(wrong_identity());
            }
        }
        // A concurrent setup, recovery or a newer sync wins.
        conn.execute(
            "UPDATE accounts SET namespace=?1,namespace_id=?2,username=?3
             WHERE origin=?4 AND namespace=?5 AND username=?6 AND namespace_id IS ?7
               AND coalesce(owner,codex,claude)=?8 AND (owner IS NOT NULL)=?9",
            params![
                namespace,
                id,
                owner,
                self.origin,
                self.namespace,
                self.username,
                self.namespace_id,
                self.path,
                self.owner_profile
            ],
        )?;
        Ok(())
    }
}

/// 2.4 kept an address-only device profile as the owner profile. Its failed
/// directory lookups marked working chats as unknown. Retire the profile and
/// keep every address and chat that uses the account.
fn retire_scoped_owners(conn: &Connection) -> Result<()> {
    let owners = conn
        .prepare("SELECT origin,namespace,owner FROM accounts WHERE owner IS NOT NULL")?
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (origin, namespace, owner) in owners {
        if profile::scoped(Path::new(&owner)) {
            conn.execute(
                "UPDATE accounts SET owner=NULL WHERE origin=? AND namespace=? AND owner=?",
                params![origin, namespace, owner],
            )?;
        }
    }
    Ok(())
}

/// Refresh each account and destination using its own credential. Never infer
/// membership or an address from a project path, session or display name.
pub async fn sync(origin: Option<&str>) -> Result<()> {
    use futures_util::{StreamExt, stream};
    let conn = db()?;
    retire_scoped_owners(&conn)?;
    let accounts = conn
        .prepare(
            "SELECT origin, namespace, username, namespace_id, coalesce(owner,codex,claude),owner IS NOT NULL
             FROM accounts WHERE (?1 IS NULL OR origin=?1) AND coalesce(owner,codex,claude) IS NOT NULL",
        )?
        .query_map([origin], |r| {
            Ok(AccountSnapshot {
                origin: r.get(0)?,
                namespace: r.get(1)?,
                username: r.get(2)?,
                namespace_id: r.get(3)?,
                path: r.get(4)?,
                owner_profile: r.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    // A slow or unreachable origin must not starve other accounts. Each write
    // checks the captured identity again, without holding locks across network I/O.
    let refresh_accounts = stream::iter(accounts)
        .map(|account| async move {
            let client = profile::load(Path::new(&account.path))?;
            if client.identity() != account.origin {
                return Err(wrong_identity());
            }
            let info = client.call("me", json!({})).await?;
            account.refresh(&db()?, &client, &info)
        })
        .buffer_unordered(4)
        .collect::<Vec<_>>();
    let bindings = conn
        .prepare(&format!(
            "{SELECT_ALL} WHERE state<>'disabled' AND (?1 IS NULL OR origin=?1)"
        ))?
        .query_map([origin], Binding::row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let refresh_bindings = stream::iter(bindings)
        .map(|binding| async move {
            match binding
                .client()?
                .call("suprowire_identity", json!({}))
                .await
            {
                Ok(info) => binding.refresh(&info),
                Err(e) if e.status == 410 => retire_binding(&binding, &e).await,
                Err(e) => Err(e),
            }
        })
        .buffer_unordered(4)
        .collect::<Vec<_>>();
    let (accounts, bindings) = tokio::join!(refresh_accounts, refresh_bindings);
    accounts.into_iter().chain(bindings).collect()
}

pub fn origins() -> Result<Vec<String>> {
    Ok(db()?
        .prepare("SELECT origin FROM accounts UNION SELECT origin FROM bindings")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// A stale online row cannot outlive the receiving process.
pub(crate) fn listening(dir: &Path, host: &str, id: &str) -> Result<bool> {
    if !matches!(host, "codex" | "claude") || !canonical_id(id) {
        return Err(Error::invalid("binding"));
    }
    let lock = files::receiver_file(&dir.join(format!("{host}-{id}.lock")))?;
    match lock.try_lock_shared() {
        Ok(()) => Ok(false),
        Err(std::fs::TryLockError::WouldBlock) => Ok(true),
        Err(std::fs::TryLockError::Error(e)) => Err(e.into()),
    }
}

pub fn status() -> Result<Value> {
    let conn = db()?;
    let scope = match project() {
        Ok(root) if root.to_str().is_some() => projects::Scope::at(&conn, &root)?,
        _ => projects::Scope::default(),
    };
    let mut stmt = conn.prepare(
        "SELECT project,host,session,visibility,namespace,agent,origin,state,agent_id,
        CASE WHEN paused_until>unixepoch() THEN strftime('%Y-%m-%dT%H:%M:%SZ',paused_until,'unixepoch') END,route,generation,
        NOT EXISTS(SELECT 1 FROM hidden_previews h WHERE h.host=bindings.host AND h.session=bindings.session),
        creation_type,namespace_id
        FROM bindings LEFT JOIN chat_state USING(generation) ORDER BY namespace,project,host,agent",
    )?;
    let dir = receiver::state_dir(None)?;
    // Finish the bindings.db read before checking process locks, private
    // files and individual mailbox ledgers. Slow diagnostic I/O on one
    // mailbox must not hold up an unrelated writer's commit.
    struct StatusRow {
        project: String,
        host: String,
        session: Option<String>,
        visibility: Option<String>,
        namespace: String,
        agent: String,
        server: String,
        state: String,
        agent_id: Option<i64>,
        until: Option<String>,
        route: Option<String>,
        generation: String,
        previews: bool,
        creation: Option<String>,
        namespace_id: Option<i64>,
    }
    let rows = stmt
        .query_map([], |row| {
            Ok(StatusRow {
                project: row.get(0)?,
                host: row.get(1)?,
                session: row.get(2)?,
                visibility: row.get(3)?,
                namespace: row.get(4)?,
                agent: row.get(5)?,
                server: row.get(6)?,
                state: row.get(7)?,
                agent_id: row.get(8)?,
                until: row.get(9)?,
                route: row.get(10)?,
                generation: row.get(11)?,
                previews: row.get(12)?,
                creation: row.get(13)?,
                namespace_id: row.get(14)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let live = receiver::live::dir(&dir);
    let mut items = Vec::new();
    for row in rows {
        let host = row.host;
        let session = row.session;
        let var = if host == "codex" {
            "CODEX_THREAD_ID"
        } else {
            "CLAUDE_CODE_SESSION_ID"
        };
        let here = session.is_some() && env::var(var).ok() == session;
        let mut state = receiver::live::state(&live, &row.generation, row.state);
        // The lifetime of the lock follows the process, including crashes. No heartbeat writes.
        let generation = row.generation;
        if matches!(state.as_str(), "online" | "connecting" | "reconnecting") {
            let id = session.as_deref().unwrap_or(&generation);
            if !listening(&dir, &host, id)? {
                state = "waiting".into();
            }
        }
        let short = Path::new(&row.project)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("project");
        let until = row.until;
        if until.is_some() && state != "disabled" {
            state = "paused".into();
        }
        let route = if state == "online" {
            row.route.as_deref().unwrap_or("unverified")
        } else {
            "unverified"
        };
        let server = row.server;
        let agent_id = row.agent_id;
        let mut item = json!({"project":short,"client":host,"session":session,
           "same_project":scope.contains(&generation),
           "visibility":row.visibility,"namespace":row.namespace,"agent":row.agent,
           "server":server,"state":state,"current":here,"agent_id":agent_id,"route":route});
        if let Some(creation) = row.creation {
            item["creation_type"] = json!(creation);
        }
        if session.is_some() {
            item["previews"] = json!(row.previews);
            let preference = crate::activity::Preference::new(&server, row.namespace_id, agent_id);
            let sharing = preference.audience(&dir).unwrap_or("off");
            item["activity_sharing"] = json!(sharing);
            if here && sharing == "contacts" {
                item["activity_notice"] = json!(
                    "Activity is shared with devices and contacts that can see this address. To stop sharing, run 'suprowire activity --share off' in this chat."
                );
            }
        }
        // The service stopped opening this closed Desktop chat for its mail.
        if host == "claude"
            && route == "desktop_waiting"
            && let Some(id) = session.as_deref()
            && wake::given_up(&conn, id, wake::now())?
        {
            item["reopen"] = json!("failed");
        }
        if host == "claude"
            && session.is_some()
            && row.route.as_deref() == Some("monitor_unverified")
            && let Ok(background) = claude_cli::status(&generation)
        {
            item["background"] = background;
        }
        if state == "paused" {
            item["paused_until"] = json!(until);
        }
        if let Some(id) = agent_id {
            receiver::mailbox_status(&dir, &server, id, &generation, &mut item);
        }
        let uncertain = work::uncertain_codex(&conn, &generation)?;
        if !uncertain.is_empty() {
            item["uncertain_work"] = json!(uncertain);
        }
        items.push(item);
    }
    let accounts=conn.prepare("SELECT namespace,origin,username,preferred,owner IS NOT NULL FROM accounts ORDER BY preferred DESC,namespace")?
        .query_map([],|r|Ok(json!({"namespace":r.get::<_,String>(0)?,"server":r.get::<_,String>(1)?,
            "owner":r.get::<_,String>(2)?,"preferred":r.get::<_,bool>(3)?,"has_owner_profile":r.get::<_,bool>(4)?})))?.collect::<rusqlite::Result<Vec<Value>>>()?;
    Ok(json!({"bindings":items,"accounts":accounts}))
}

enum Registration<'a> {
    Manual(&'a str),
    Generated(Option<&'a str>),
}

struct Allocation {
    path: String,
    registered: bool,
}

async fn allocate(
    host: Host,
    root: &str,
    namespace: Option<&str>,
    origin: &str,
    registration: Registration<'_>,
    requested_visibility: Option<&str>,
) -> Result<Allocation> {
    let (custom, creation) = match registration {
        Registration::Manual(name) => (Some(name), "manual"),
        Registration::Generated(retired) => (retired, "generated"),
    };
    let conn = db()?;
    let (device, owner, first): (String, Option<String>, Option<String>) = conn
        .query_row(
            "SELECT device,a.owner,CASE ?1 WHEN 'codex' THEN a.codex ELSE a.claude END
         FROM accounts a CROSS JOIN setup WHERE a.origin=?3 AND (a.namespace=?2 OR (?2 IS NULL AND a.preferred=1))",
            params![host.key(), namespace,origin],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
        .ok_or_else(|| {
            Error::local(
                "setup",
                "Run 'suprowire connect' with a setup prompt for this workspace first.",
            )
        })?;
    if let Some(path) = first
        && !conn
            .prepare("SELECT 1 FROM bindings WHERE profile=?")?
            .exists([&path])?
    {
        let default = profile::load(Path::new(&path))?;
        if default.identity() != origin {
            return Err(wrong_identity());
        }
        match default.call("me", json!({})).await {
            Ok(info) => {
                let first_address = info["agent"]
                    .as_str()
                    .and_then(Address::parse)
                    .ok_or_else(bad_response)?;
                // A visibility flag must not skip the configured mailbox and
                // register a second one. Check the actual visibility before binding.
                if custom.is_none_or(|s| s == first_address.agent) {
                    return Ok(Allocation {
                        path,
                        registered: false,
                    });
                }
            }
            Err(e) if e.code == "agent_deleted" => {
                conn.execute(
                    "UPDATE accounts SET codex=CASE WHEN codex=?1 THEN NULL ELSE codex END,
                     claude=CASE WHEN claude=?1 THEN NULL ELSE claude END
                     WHERE origin=?2 AND (namespace=?3 OR (?3 IS NULL AND preferred=1))",
                    params![path, default.identity(), namespace],
                )?;
            }
            Err(e) => return Err(e),
        }
    }
    let owner = owner.ok_or_else(|| Error::local(
        "profile_required",
        "Use a separate agent profile for this project or configure owner registration during setup.",
    ))?;
    let owner = Path::new(&owner);
    let account = profile::load(owner)?;
    if account.identity() != origin {
        return Err(wrong_identity());
    }
    // A device-specific suffix keeps two checkouts of the same repository independent.
    // The full path, machine identifier and local session IDs never leave the device.
    let suffix = fingerprint(&json!([device, root, namespace, host.key()]));
    let default = format!("{}-{}", host.key(), &suffix[..10]);
    let agent = custom.unwrap_or(&default);
    if !name(agent) {
        return Err(Error::invalid("agent name"));
    }
    let dir = files::parent(owner).join("agents");
    let mut path = dir.join(format!("{agent}.json"));
    // Renaming leaves the private profile where the receiver expects it.
    // Reusing the freed name must allocate a separate credential.
    let mut occupied =
        conn.prepare("SELECT 1 FROM bindings WHERE profile=? AND agent NOT GLOB '*/'||?")?;
    let mut index = 0;
    while occupied.exists(params![path_str(&path)?, agent])? {
        index += 1;
        path = dir.join(format!("{agent}.{index}.json"));
    }
    if path.try_exists()? {
        let saved = profile::load(&path)?;
        if saved.identity() != account.identity() {
            return Err(wrong_identity());
        }
        let owner_of_file = saved.call("me", json!({})).await;
        if let Ok(ref info) = owner_of_file
            && info["agent"]
                .as_str()
                .and_then(Address::parse)
                .is_none_or(|a| a.agent != agent || namespace.is_some_and(|ns| ns != a.namespace))
        {
            return Err(wrong_identity());
        }
        if let Err(e) = owner_of_file {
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
                            .and_then(Address::parse)
                            .is_some_and(|a| a.agent == agent)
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
    let registered = !path.try_exists()?;
    if registered {
        // Defaults apply only to new registrations. Reused profiles keep their visibility.
        profile::provision(
            &account,
            &path,
            "register",
            json!({"name":agent,"visibility":requested_visibility.unwrap_or("namespace"),
                "creation_type":creation}),
        )
        .await
        .map_err(|mut e| {
            if e.code == "pending" && requested_visibility.is_none() {
                e.message.push_str(" If you started a private registration with an older client, repeat the connection with --private.");
            }
            if e.code == "already_exists" {
                Error::local(
                    "address_taken",
                    "This address already exists. Move it here with a one-use device link?",
                )
            } else {
                e
            }
        })?;
    }
    Ok(Allocation {
        path: private_path(&path)?,
        registered,
    })
}

async fn reactivate(
    client: &Client,
    owner: &Path,
    address: Address<'_>,
    host: Host,
    session: &str,
) -> Result<String> {
    let listing = client.call("agents", json!({})).await?;
    let full = address.to_string();
    let entry = listing["agents"]
        .as_array()
        .ok_or_else(bad_response)?
        .iter()
        .find(|row| row["agent"] == full)
        .ok_or_else(|| {
            Error::new(
                404,
                "not_found",
                "Address not found under the restored account.",
            )
        })?;
    let id = positive_id(entry, "agent_id")?;
    if db()?
        .prepare("SELECT 1 FROM bindings WHERE origin=? AND agent=? AND agent_id<>?")?
        .exists(params![client.identity(), full, id])?
    {
        return Err(wrong_identity());
    }
    // Keep an interrupted rotation resumable in this chat only. The server
    // checks the participant ID and inactive state again in its transaction.
    let request = fingerprint(&json!([client.token, id, host.key(), session]));
    let path = files::parent(owner)
        .join("agents")
        .join(format!("restored-{request}.json"));
    if !path.try_exists()? {
        if entry["active"] != false && !path.with_extension("json.pending").try_exists()? {
            return Err(Error::local(
                "address_active",
                "Only a disabled address can be reactivated.",
            ));
        }
        profile::provision(
            client,
            &path,
            "rotate",
            json!({"name":address.agent,"disabled_id":id}),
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
    #[arg(short, long, value_parser = crate::name_arg)]
    pub workspace: Option<String>,
    /// Full address, e.g. alice/shop/qa or alice/qa.
    #[arg(conflicts_with_all = ["name","profile"], value_parser = crate::address_arg)]
    pub address: Option<String>,
    /// Share the new address with the workspace (the default).
    #[arg(long)]
    pub shared: bool,
    /// Keep the new address private. To change it later use 'workspace visibility'.
    #[arg(long, conflicts_with = "shared")]
    pub private: bool,
    /// Choose a new agent name instead of the generated one.
    #[arg(long, conflicts_with = "profile", value_parser = crate::name_arg)]
    pub name: Option<String>,
    /// Move the selected address from another chat on this computer.
    #[arg(long, hide = true)]
    pub replace: bool,
}

impl Destination {
    fn requested_visibility(&self) -> Option<&'static str> {
        if self.private {
            Some("private")
        } else if self.shared {
            Some("namespace")
        } else {
            None
        }
    }

    pub fn requested(&self) -> Result<Option<Address<'_>>> {
        if self.workspace.as_deref().is_some_and(|s| !name(s))
            || self.name.as_deref().is_some_and(|s| !name(s))
        {
            return Err(Error::invalid("workspace or name"));
        }
        let Some(value) = self.address.as_deref() else {
            return Ok(None);
        };
        let address = Address::parse(value).ok_or_else(|| Error::invalid("address"))?;
        if self
            .workspace
            .as_deref()
            .is_some_and(|s| s != address.namespace)
        {
            return Err(Error::invalid("address workspace"));
        }
        Ok(Some(address))
    }
}

pub async fn connect(
    opts: Destination,
    provided: Option<&Path>,
    server: Option<&str>,
) -> Result<Value> {
    connect_from(
        opts,
        provided.map_or(Source::Account(server), Source::Profile),
    )
    .await
}

#[derive(Clone, Copy)]
pub(crate) enum Source<'a> {
    Account(Option<&'a str>),
    Reactivate(Option<&'a str>),
    Profile(&'a Path),
    Device(&'a crate::device::Link),
    Member(&'a crate::invitation::Member, bool),
}

pub(crate) async fn connect_from(opts: Destination, source: Source<'_>) -> Result<Value> {
    let host = Host::detect(opts.client)?;
    let requested = opts.requested()?;
    let custom = requested.map(|a| a.agent).or(opts.name.as_deref());
    let replace = opts.replace;
    let session = host.session(None)?;
    if host == Host::Codex {
        crate::codex_check::observe_frontend(&session, true);
    }
    let project = project()?;
    let root = path_str(&project)?;
    let _guard = pairing_lock().await?;
    let mut conn = db()?;
    let here = conn
        .query_row(
            "SELECT project,namespace,agent,origin FROM bindings WHERE host=? AND session=?",
            params![host.key(), session],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            },
        )
        .optional()?;
    let mut origin = match source {
        Source::Account(server) | Source::Reactivate(server) => {
            server.map(crate::cutover::setup_origin).transpose()?
        }
        Source::Device(link) => Some(link.client.identity().to_owned()),
        Source::Member(link, _) => Some(link.client.identity().to_owned()),
        Source::Profile(_) => None,
    };
    let mut target = match source {
        Source::Device(link) => Some(link.agent.clone()),
        Source::Profile(path) => {
            let client = profile::load(path)?;
            origin = Some(client.identity().to_owned());
            let id = client.call("suprowire_identity", json!({})).await?;
            Some(id["agent"].as_str().ok_or_else(bad_response)?.to_owned())
        }
        _ => opts.address.clone(),
    };
    let mut selected = opts.workspace.clone();
    if let Some(agent) = target.as_deref() {
        let address = Address::parse(agent).ok_or_else(bad_response)?;
        if selected
            .as_deref()
            .is_some_and(|ns| ns != address.namespace)
        {
            return Err(wrong_identity());
        }
        selected = Some(address.namespace.to_owned());
    }
    if let Some((project, ns, agent, bound)) = here {
        if project != root
            || origin.as_ref().is_some_and(|o| o != &bound)
            || selected.as_ref().is_some_and(|v| v != &ns)
            || target.as_ref().is_some_and(|v| v != &agent)
            || custom.is_some_and(|name| Address::parse(&agent).is_none_or(|a| a.agent != name))
        {
            return Err(Error::local(
                "already_paired",
                "This chat already receives a different address. Choose a separate chat.",
            ));
        }
        origin = Some(bound);
        selected = Some(ns);
        target = Some(agent);
    }
    if selected.is_none() {
        if let Some(url) = origin.as_deref() {
            selected = server_namespace(&conn, url, None)?;
        } else if let Some((url, ns)) = conn
            .query_row(
                "SELECT origin,namespace FROM accounts WHERE preferred=1",
                [],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?
        {
            selected = Some(ns);
            origin = Some(url);
        }
    } else if origin.is_none()
        && let Some(ns) = &selected
    {
        origin = unique_origin(&conn, ns)?;
    }
    let origin = origin.ok_or_else(|| {
        Error::local(
            "setup",
            "Run 'suprowire connect' with a setup prompt for this workspace first.",
        )
    })?;
    struct Prior {
        host: String,
        path: String,
        session: Option<String>,
        agent: String,
        origin: String,
        namespace: String,
        generation: String,
        credential: String,
    }
    // A named request always resolves the exact mailbox, even when its
    // profile file still has the name used before a rename.
    let mut candidates = conn
        .prepare(
            "SELECT profile,session,agent,origin,namespace,generation,credential,host FROM bindings
         WHERE ((project=?1 AND host=?2) OR ?4 IS NOT NULL) AND namespace=?3 AND (?4 IS NULL OR agent=?4)
         AND (?4 IS NOT NULL OR ?5 IS NOT NULL OR generation NOT IN work_senders)
         AND (?5 IS NULL OR agent GLOB '*/'||?5) AND origin=?6 LIMIT 2",
        )?
        .query_map(params![root, host.key(), selected, target, custom,origin], |r| {
            Ok(Prior {
                host: r.get(7)?,
                path: r.get(0)?,
                session: r.get(1)?,
                agent: r.get(2)?,
                origin: r.get(3)?,
                namespace: r.get(4)?,
                generation: r.get(5)?,
                credential: r.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if candidates.len() > 1 {
        return Err(Error::local(
            "choose_address",
            "Several addresses belong to this project. Specify the full address.",
        ));
    }
    let mut prior = candidates.pop();
    // A disconnected address may have been deleted on another computer while
    // its receiver was closed. Only an explicit connect can register it again.
    let mut retired_name = None;
    if let Some(p) = &prior
        && let Ok(saved) = profile::load(Path::new(&p.path))
        && saved.identity() == p.origin
        && fingerprint(&json!(saved.token)) == p.credential
        && matches!(saved.call("me",json!({})).await, Err(e) if e.code=="agent_deleted")
    {
        let tx = conn.transaction()?;
        forget_generation(&tx, &p.generation)?;
        tx.commit()?;
        crate::activity::prune(&conn);
        retired_name = Address::parse(&p.agent).map(|a| a.agent.to_owned());
        prior = None;
    }
    if replace && prior.is_none() {
        return Err(Error::local(
            "not_paired",
            "Select an address already paired on this computer to move it.",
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
            "This address already receives messages in another chat. Move it here?",
        ));
    }
    let check_destination = |server: &str, namespace: &str, agent: &str| -> Result<()> {
        if server != origin
            || prior
                .as_ref()
                .is_some_and(|p| p.agent != agent || p.origin != origin || p.namespace != namespace)
            || selected.as_deref().is_some_and(|s| s != namespace)
            || target.as_deref().is_some_and(|v| v != agent)
            || custom.is_some_and(|s| Address::parse(agent).map(|a| a.agent) != Some(s))
        {
            return Err(wrong_identity());
        }
        if !replace
            && conn
                .prepare(
                    "SELECT 1 FROM bindings WHERE origin=? AND namespace=? AND agent=?
            AND (generation NOT IN (SELECT generation FROM sender_projects WHERE project=?) OR host<>?)",
                )?
                .exists(params![origin, namespace, agent, root, host.key()])?
        {
            return Err(Error::local(
                "address_taken",
                "This address is assigned to another chat. Move it here?",
            ));
        }
        Ok(())
    };
    let mut shared_by_default = false;
    let path = match (source, prior.as_ref()) {
        (Source::Profile(path), _) => private_path(path)?,
        (Source::Reactivate(_), _) => {
            let address = requested.ok_or_else(|| Error::invalid("full address"))?;
            let owner = owner_path_for(Some(address.namespace), Some(&origin))?;
            let client = profile::load(&owner)?;
            check_destination(client.identity(), address.namespace, &address.to_string())?;
            reactivate(&client, &owner, address, host, &session).await?
        }
        (Source::Device(link), prior) => {
            // While holding the pairing lock, reject any collision before rotating the remote key.
            check_destination(link.client.identity(), &link.namespace, &link.agent)?;
            private_path(
                &link
                    .redeem(host, &session, prior.map(|p| p.path.as_str()))
                    .await?,
            )?
        }
        (Source::Account(_), Some(p)) => p.path.clone(),
        (Source::Member(_, _), Some(_)) => return Err(wrong_identity()),
        (Source::Member(_, _) | Source::Account(_), None) => {
            if let Source::Member(link, installed) = source {
                // A new membership address is always named by its user. Check
                // before redeeming, so the one-use link stays valid for a retry.
                if custom.is_none() {
                    return Err(Error::local(
                        "name_required",
                        "Ask the user what to name this address, then run connect again with --name, e.g. --name claude.",
                    ));
                }
                if conn
                    .prepare("SELECT 1 FROM accounts WHERE namespace=? AND origin=?")?
                    .exists(params![selected, origin])?
                {
                    return Err(Error::local(
                        "namespace_in_use",
                        "This workspace already has a local account. Use connect for another chat.",
                    ));
                }
                link.redeem(host, &session, installed).await?;
            }
            if let Some(address) = requested
                && !conn
                    .prepare(
                        "SELECT 1 FROM accounts WHERE namespace=? AND username=? AND origin=?",
                    )?
                    .exists([address.namespace, address.owner, &origin])?
            {
                return Err(wrong_identity());
            }
            let allocation = allocate(
                host,
                root,
                selected.as_deref(),
                &origin,
                match custom {
                    Some(name) => Registration::Manual(name),
                    None => Registration::Generated(retired_name.as_deref()),
                },
                opts.requested_visibility(),
            )
            .await?;
            shared_by_default = allocation.registered && opts.requested_visibility().is_none();
            allocation.path
        }
    };
    let client = profile::load(Path::new(&path))?;
    let identity = client.call("suprowire_identity", json!({})).await?;
    let namespace = identity["namespace"]
        .as_str()
        .filter(|s| name(s))
        .ok_or_else(bad_response)?;
    let agent = identity["agent"]
        .as_str()
        .filter(|s| Address::parse(s).is_some_and(|a| a.namespace == namespace))
        .ok_or_else(bad_response)?;
    check_destination(client.identity(), namespace, agent)?;
    if let Source::Device(link) = source
        && (link.namespace != namespace || link.agent != agent)
    {
        return Err(wrong_identity());
    }
    let visibility = identity["visibility"]
        .as_str()
        .filter(|v| matches!(*v, "private" | "namespace"))
        .ok_or_else(bad_response)?;
    if let Some(requested) = opts.requested_visibility()
        && requested != visibility
    {
        let address = Address::parse(agent).ok_or_else(bad_response)?;
        return Err(Error::local(
            if visibility == "private" {
                "private_agent"
            } else {
                "shared_agent"
            },
            format!(
                "This address already exists and is {}. Reconnect without the visibility flag to keep it. For a new address, keep the flag and add --name <new-name> in an unpaired chat. Only if the user requests changing this address, run 'suprowire workspace -w {namespace} visibility {} {}'.",
                crate::visibility_label(&json!(visibility))
                    .as_str()
                    .unwrap_or(visibility),
                address.agent,
                crate::visibility_label(&json!(requested))
                    .as_str()
                    .unwrap_or(requested),
            ),
        ));
    }
    let credential = fingerprint(&json!(client.token));
    if let Some(p) = &prior
        && (p.host != host.key()
            || p.session.as_deref() != Some(&session)
            || p.path != path
            || p.credential != credential)
    {
        forget_access(&p.generation, &p.origin).await?;
    }
    let tx = conn.transaction()?;
    tx.execute("INSERT INTO bindings(project,host,session,visibility,profile,origin,namespace,agent,generation,credential,state,namespace_id,agent_id,creation_type)
        VALUES(?,?,?,?,?,?,?,?,?,?,'waiting',?,?,?) ON CONFLICT(origin,agent) DO UPDATE SET
        project=excluded.project,host=excluded.host,session=excluded.session,visibility=excluded.visibility,profile=excluded.profile,credential=excluded.credential,
        namespace_id=excluded.namespace_id,agent_id=excluded.agent_id,creation_type=excluded.creation_type,
        generation=CASE WHEN host=excluded.host AND session=excluded.session AND profile=excluded.profile AND credential=excluded.credential THEN generation ELSE excluded.generation END,
        state=CASE WHEN host=excluded.host AND session=excluded.session AND profile=excluded.profile AND credential=excluded.credential THEN state ELSE 'waiting' END",
        params![root,host.key(),session,visibility,path,client.identity(),namespace,agent,Uuid::new_v4().to_string(),credential,positive_id(&identity,"namespace_id")?, positive_id(&identity,"agent_id")?,profile::creation_type(&identity)])?;
    tx.execute("DELETE FROM notices WHERE generation NOT IN (SELECT generation FROM bindings) AND (answered IS NULL OR answered<unixepoch()-600)",[])?;
    if host == Host::Claude && env::var("CLAUDE_CODE_ENTRYPOINT").as_deref() == Ok("cli") {
        let binding = tx.query_row(
            &format!("{SELECT_ALL} WHERE host='claude' AND session=?"),
            [&session],
            Binding::row,
        )?;
        claude_cli::remember(&tx, &binding)?;
    }
    tx.commit()?;
    crate::activity::prune(&conn);
    let mut result = json!({"client":host.key(),"session":session,"agent":agent,"namespace":namespace,"server":client.identity()});
    if shared_by_default && visibility == "namespace" {
        let address = Address::parse(agent).ok_or_else(bad_response)?;
        result["visibility_notice"] = json!(format!(
            "Shared with the workspace by default. If the user asked for a private address, run 'suprowire workspace -w {namespace} visibility {} private'. Use --private for new private addresses.",
            address.agent
        ));
    }
    Ok(result)
}

pub fn set_pause(host: Host, until: Option<i64>) -> Result<Value> {
    let chat = current(host, None)?;
    let changed = db()?.execute(
        "INSERT INTO chat_state(generation,paused_until)
        SELECT generation,? FROM bindings WHERE generation=? AND session=? AND state<>'disabled'
        ON CONFLICT(generation) DO UPDATE SET paused_until=excluded.paused_until",
        params![until, chat.generation, chat.session],
    )?;
    if changed == 0 {
        return Err(not_paired());
    }
    Ok(
        json!({"agent":chat.agent,"client":host.key(),"paused":until.is_some(),
       "paused_until":until.map(crate::pause::timestamp).transpose()?}),
    )
}

pub async fn disconnect(host: Host) -> Result<Value> {
    let session = host.session(None)?;
    let _guard = pairing_lock().await?;
    let previous = db()?
        .query_row(
            "SELECT generation,origin FROM bindings WHERE host=? AND session=?",
            params![host.key(), session],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?;
    let conn = db()?;
    let n = conn.execute(
        "UPDATE bindings SET session=NULL,state='off',generation=? WHERE host=? AND session=?",
        params![Uuid::new_v4().to_string(), host.key(), session],
    )?;
    crate::activity::prune(&conn);
    let mut result = json!({"enabled":false,"changed":n>0,"client":host.key()});
    if let Some((generation, origin)) = previous
        && !forget_access(&generation, &origin).await?
    {
        result["remote_revocation_unconfirmed"] = json!(true);
    }
    Ok(result)
}

fn forget_generation(conn: &Connection, generation: &str) -> Result<()> {
    conn.execute(
        "UPDATE accounts SET
           codex=CASE WHEN codex=b.profile THEN NULL ELSE codex END,
           claude=CASE WHEN claude=b.profile THEN NULL ELSE claude END
         FROM bindings b WHERE b.generation=? AND accounts.origin=b.origin AND accounts.namespace=b.namespace",
        [generation],
    )?;
    conn.execute("DELETE FROM notices WHERE generation=?", [generation])?;
    conn.execute("DELETE FROM bindings WHERE generation=?", [generation])?;
    Ok(())
}

fn forget_namespace(conn: &Connection, origin: &str, ws: &str, id: i64) -> Result<()> {
    // NULL belongs to local state from before namespace IDs were supported.
    let target = "origin=?1 AND namespace=?2 AND (namespace_id=?3 OR namespace_id IS NULL)";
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
            AND rowid=(SELECT rowid FROM accounts ORDER BY owner IS NULL,namespace,origin LIMIT 1)", [])?;
    }
    Ok(())
}

pub async fn delete_namespace(client: &Client, ws: &str) -> Result<Value> {
    if !name(ws) {
        return Err(Error::invalid("namespace"));
    }
    let _guard = pairing_lock().await?;
    let mut conn = db()?;
    let scope = [client.identity(), ws];
    let pending = conn
        .query_row(
            "SELECT namespace_id FROM namespace_deletions WHERE origin=? AND namespace=?",
            scope,
            |r| r.get::<_, i64>(0),
        )
        .optional()?;
    let id = if let Some(id) = pending {
        id
    } else {
        let local_ids = conn
            .prepare(
                "SELECT namespace_id FROM accounts WHERE origin=?1 AND namespace=?2
            UNION SELECT namespace_id FROM bindings WHERE origin=?1 AND namespace=?2",
            )?
            .query_map(scope, |r| r.get::<_, Option<i64>>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let directory = client.call("namespaces", json!({})).await?;
        let entries = directory["namespaces"]
            .as_array()
            .ok_or_else(bad_response)?;
        let Some(entry) = entries.iter().find(|row| row["namespace"] == ws) else {
            // The authorized directory has no live registration. Prune only the locally known incarnation.
            let tx = conn.transaction()?;
            for id in local_ids {
                forget_namespace(&tx, client.identity(), ws, id.unwrap_or(0))?;
            }
            tx.commit()?;
            crate::activity::prune(&conn);
            return Ok(json!({"namespace":ws,"deleted":true,"changed":false}));
        };
        let id = entry["namespace_id"]
            .as_i64()
            .filter(|id| *id > 0)
            .ok_or_else(bad_response)?;
        conn.execute(
            "INSERT INTO namespace_deletions(origin,namespace,namespace_id) VALUES(?,?,?)",
            params![client.identity(), ws, id],
        )?;
        id
    };
    let result = match client
        .call(
            "delete_namespace",
            json!({"namespace":ws,"namespace_id":id}),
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
                    "DELETE FROM namespace_deletions WHERE origin=? AND namespace=?",
                    scope,
                )?;
            }
            if e.code == "last_server_admin" {
                e.message = "This workspace contains the last active server administrator. Keep a server administrator in another workspace before deleting it.".into();
            }
            return Err(e);
        }
    };
    if result["namespace"] != ws
        || result["namespace_id"] != id
        || result["deleted"] != true
        || !result["changed"].is_boolean()
    {
        return Err(bad_response());
    }
    let tx = conn.transaction()?;
    forget_namespace(&tx, client.identity(), ws, id)?;
    tx.execute(
        "DELETE FROM namespace_deletions WHERE origin=? AND namespace=?",
        scope,
    )?;
    tx.commit()?;
    crate::activity::prune(&conn);
    Ok(result)
}

pub async fn delete_address(client: &Client, agent: &str) -> Result<Value> {
    client.check_scope("delete_agent")?;
    let address = Address::parse(agent).ok_or_else(|| Error::invalid("address"))?;
    let owner = address.owner;
    let name = address.agent;
    let identity = client.call("me", json!({})).await?;
    if identity["namespace"] != address.namespace
        || identity["owner"] != owner
        || !matches!(identity["role"].as_str(), Some("admin" | "member"))
    {
        return Err(Error::new(
            403,
            "forbidden",
            "Select an address belonging to this owner.",
        ));
    }
    let ws = identity["namespace"]
        .as_str()
        .filter(|w| suprowire::name(w))
        .ok_or_else(bad_response)?;
    let _guard = pairing_lock().await?;
    let mut conn = db()?;
    let target = [client.identity(), ws, agent];
    let pending = conn.query_row(
        "SELECT agent_id,generation FROM address_deletions WHERE origin=? AND namespace=? AND agent=?",
        target, |r| Ok((r.get::<_,i64>(0)?,r.get::<_,Option<String>>(1)?)),
    ).optional()?;
    let (id, generation) = if let Some(pending) = pending {
        pending
    } else {
        let entries = client.call("agents", json!({})).await?;
        let entries = entries["agents"].as_array().ok_or_else(bad_response)?;
        let generation: Option<String> = conn
            .query_row(
                "SELECT generation FROM bindings WHERE origin=? AND namespace=? AND agent=?",
                target,
                |r| r.get(0),
            )
            .optional()?;
        let Some(entry) = entries.iter().find(|row| row["agent"] == agent) else {
            if let Some(gen_id) = &generation {
                let tx = conn.transaction()?;
                forget_generation(&tx, gen_id)?;
                tx.commit()?;
                crate::activity::prune(&conn);
            }
            return Ok(json!({"namespace":ws,"agent":agent,"deleted":true,"changed":false}));
        };
        let id = entry["agent_id"]
            .as_i64()
            .filter(|id| *id > 0)
            .ok_or_else(bad_response)?;
        // Persist the target before the request. A retry cannot delete a new
        // registration with the same name or remove a newly paired local chat.
        conn.execute(
            "INSERT INTO address_deletions(origin,namespace,agent,agent_id,generation,namespace_id) VALUES(?,?,?,?,?,?)",
            params![client.identity(), ws, agent, id, generation,identity["namespace_id"].as_i64()],
        )?;
        (id, generation)
    };
    let result = client
        .call("delete_agent", json!({"name":name,"agent_id":id}))
        .await?;
    if result["namespace"] != ws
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
        "DELETE FROM address_deletions WHERE origin=? AND namespace=? AND agent=?",
        target,
    )?;
    tx.commit()?;
    crate::activity::prune(&conn);
    Ok(result)
}

/// Replies one address may send in one conversation in ten minutes.
const REPLIES: i64 = 6;

/// Count a reply against its address and conversation, whichever tool sends
/// it, so an agent cannot leave a loop by switching tools. A retry with the
/// same key spends nothing.
pub(crate) fn reserve_reply(client: &Client, tid: &str, key: &str, next: &str) -> Result<Place> {
    use sha2::{Digest, Sha256};
    Place {
        sender: Sha256::digest(client.token.as_bytes()).to_vec(),
        tid: tid.to_owned(),
        key: key.to_owned(),
        holding: false,
        open: db,
    }
    .take(next)
}

/// A reply's place in the loop guard. Attempts with the same key share one
/// place, in any process, and it stays while any of them runs. A reply keeps
/// it for ten minutes from the last time it was or may have been sent. It is
/// free again only when every attempt failed for certain.
pub(crate) struct Place {
    sender: Vec<u8>,
    tid: String,
    key: String,
    /// This attempt holds the place and has not finished.
    holding: bool,
    open: fn() -> Result<Connection>,
}

impl Place {
    fn take(mut self, next: &str) -> Result<Self> {
        let mut conn = (self.open)()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        // Attempts that began over an hour ago and left no result have stopped.
        tx.execute(
            "DELETE FROM reply_budget WHERE at<=unixepoch()-600 AND (holders=0 OR held<=unixepoch()-3600)",
            [],
        )?;
        let shared = tx.execute(
            "UPDATE reply_budget SET holders=holders+1, held=unixepoch() WHERE sender=? AND tid=? AND key=?",
            params![self.sender, self.tid, self.key],
        )? > 0;
        if !shared {
            let sent: i64 = tx.query_row(
                "SELECT count(*) FROM reply_budget WHERE sender=? AND tid=?",
                params![self.sender, self.tid],
                |r| r.get(0),
            )?;
            if sent >= REPLIES {
                return Err(Error::local(
                    "loop_guard",
                    format!(
                        "Six replies from this address in this conversation in ten minutes. {next}"
                    ),
                ));
            }
            tx.execute(
                "INSERT INTO reply_budget(sender,tid,key,at,holders,held) VALUES(?,?,?,unixepoch(),1,unixepoch())",
                params![self.sender, self.tid, self.key],
            )?;
        }
        tx.commit()?;
        self.holding = true;
        Ok(self)
    }

    /// End this attempt. A reply counts once, for ten minutes from the last
    /// time it was or may have been sent.
    fn finish(&mut self, end: End) {
        if !std::mem::take(&mut self.holding) {
            return;
        }
        // A place kept by a failed cleanup only expires later.
        let Ok(conn) = (self.open)() else { return };
        let at = params![self.sender, self.tid, self.key];
        let _ = if end != End::Free {
            // The server already had the reply from an earlier attempt. One
            // that ended has counted it from its end. Without one, count from now.
            let since = if end == End::Replayed {
                "CASE WHEN sent THEN at ELSE unixepoch() END"
            } else {
                "unixepoch()"
            };
            conn.execute(
                &format!(
                    "INSERT INTO reply_budget(sender,tid,key,at,holders,held,sent)
                     VALUES(?,?,?,unixepoch(),0,unixepoch(),1)
                     ON CONFLICT DO UPDATE SET holders=max(holders-1,0), sent=1, at={since}"
                ),
                at,
            )
        } else {
            conn.execute(
                "UPDATE reply_budget SET holders=max(holders-1,0) WHERE sender=? AND tid=? AND key=?",
                at,
            )
            .and_then(|_| {
                conn.execute(
                    "DELETE FROM reply_budget WHERE sender=? AND tid=? AND key=? AND holders=0 AND NOT sent",
                    at,
                )
            })
        };
    }

    /// Nothing reached the server for the message itself.
    pub(crate) fn free(mut self) {
        self.finish(End::Free);
    }

    /// The reply was sent now, or may have been.
    pub(crate) fn sent(mut self) {
        self.finish(End::Sent);
    }

    /// The server accepted the reply now, or had it from an earlier attempt.
    pub(crate) fn accepted(mut self, receipt: &Value) {
        self.finish(if receipt["replayed"] == true {
            End::Replayed
        } else {
            End::Sent
        });
    }

    /// A failure before the message was requested, or a refusal by the
    /// server, sent nothing. A timeout, a lost connection or a server error
    /// may have sent the reply.
    pub(crate) fn failed(self, error: &Error, requested: bool) {
        if !requested || (400..500).contains(&error.status) && error.status != 408 {
            self.free();
        } else {
            self.sent();
        }
    }
}

impl Drop for Place {
    /// An attempt that ends without a result, such as a cancelled call, may
    /// have sent the reply.
    fn drop(&mut self) {
        self.finish(End::Sent);
    }
}

#[derive(PartialEq)]
enum End {
    Free,
    Sent,
    Replayed,
}

// The agent never chooses a recipient, credential, conversation or retry key for an automatic reply.
pub enum Action<'a> {
    Read,
    Answer(Option<&'a str>),
}
pub async fn handle(binding: &Binding, mid: &str, action: Action<'_>) -> Result<Value> {
    Ok(handle_with_reply(binding, mid, action).await?.0)
}

// Only a fresh, successful acknowledgement has an original to display.
// Its optional reply has a different message ID and read timestamp.
pub struct Answer {
    pub incoming: Value,
    pub sent: Option<Value>,
}

/// Mail from another agent of this address's owner is the owner's own
/// request. The client opened the sealed letter and checked its sender's
/// owner against the one the server recorded when it accepted the mail.
fn own_agent(message: &Value) -> bool {
    let address = |key| message[key].as_str().and_then(Address::parse);
    message["sealed"] == true
        && address("sender")
            .zip(address("recipient"))
            .is_some_and(|(from, to)| from.owner == to.owner && from != to)
}

pub async fn handle_with_reply(
    binding: &Binding,
    mid: &str,
    action: Action<'_>,
) -> Result<(Value, Option<Answer>)> {
    if !canonical_id(mid) {
        return Err(Error::invalid("message ID"));
    }
    let (tid, seq, session, host, publishing) = {
        let conn = db()?;
        let stored = || {
            conn.query_row(
                "SELECT tid,seq,session,host FROM notice_targets WHERE generation=? AND mid=?",
                params![binding.generation, mid],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        false,
                    ))
                },
            )
            .optional()
        };
        if let Some(target) = stored()? {
            target
        } else if let Some(item) = notice::publishing(&conn, binding.host, &binding.session, mid)?
            && item.generation == binding.generation
        {
            (
                item.tid,
                item.seq,
                binding.session.clone(),
                binding.host.key().to_owned(),
                true,
            )
        } else {
            stored()?.ok_or_else(not_paired)?
        }
    };
    // Serialize competing replies in the destination chat without blocking
    // other work chats that happen to use the same mailbox.
    let _guard = if matches!(action, Action::Answer(_)) {
        if !canonical_id(&session) {
            return Err(Error::invalid("session"));
        }
        let file = files::receiver_file(
            &receiver::state_dir(None)?.join(format!("reply-{session}.lock")),
        )?;
        Some(
            tokio::task::spawn_blocking(move || {
                file.lock()?;
                Ok::<_, std::io::Error>(file)
            })
            .await??,
        )
    } else {
        None
    };
    let client = binding.client()?;
    let args = json!({"after":(seq-1).to_string(),"limit":1});
    let mut result = if publishing && matches!(action, Action::Read) {
        crate::encryption::preview(&client, args).await?
    } else {
        client.call("suprowire_inbox", args).await?
    };
    let message = result
        .get_mut("messages")
        .and_then(|items| items.get_mut(0))
        .ok_or_else(wrong_identity)?;
    if message["id"] != mid || message["thread_id"] != tid || message["recipient"] != binding.agent
    {
        return Err(wrong_identity());
    }
    if message["unavailable"].is_string() {
        return Err(Error::local(
            "unverified_message",
            "This message could not be authenticated. Check your encryption keys.",
        ));
    }
    if message["read_at"].is_string() {
        return Ok((json!({"already_read":true,"message_id":mid}), None));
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
    message
        .as_object_mut()
        .ok_or_else(bad_response)?
        .remove("return_id");
    let Action::Answer(body) = action else {
        let own = own_agent(message);
        return Ok((json!({"message":message,"own_agent":own}), None));
    };
    if body.is_some_and(|s| s.trim().is_empty() || s.contains('\0') || s.chars().count() > 16000) {
        return Err(Error::invalid("body"));
    }
    let reply = if let Some(text) = body {
        // Automatic answers and replies from this address share one budget.
        let place = reserve_reply(
            &client,
            &tid,
            &format!("auto-{mid}"),
            "Leave this message unread for human review.",
        )?;
        if let Err(error) = conn.execute(
            "UPDATE notices SET answered=coalesce(answered,unixepoch()) WHERE generation=? AND mid=?",
            params![binding.generation, mid],
        ) {
            place.free();
            return Err(error.into());
        }
        let mut requested = false;
        let args = json!({"thread_id":tid,"body":text,"idempotency_key":format!("auto-{mid}")});
        match crate::encryption::send_tracked(&client, "suprowire_reply", args, &mut requested)
            .await
        {
            Ok(sent) => {
                place.accepted(&sent);
                Some(sent)
            }
            Err(error) => {
                place.failed(&error, requested);
                return Err(error);
            }
        }
    } else {
        None
    };
    let ack = client
        .call("suprowire_acknowledge", json!({"message_id":mid}))
        .await?;
    handoff::acknowledged(&conn, &binding.generation, mid, &host, &session, &ack)?;
    Ok((
        json!({"message_id":mid,"read_at":ack["read_at"],"replied":body.is_some()}),
        Some(Answer {
            incoming: message.take(),
            sent: reply,
        }),
    ))
}

// Only defer operations that the next supervisor tick can safely perform.
// In particular, never repeat a host submission or a remote write here.
#[derive(Default)]
struct Contention {
    warned: Option<std::time::Instant>,
}

impl Contention {
    fn check<T>(&mut self, step: &str, result: Result<T>) -> Result<Option<T>> {
        let Err(error) = result else {
            return result.map(Some);
        };
        let Some(sqlite) = error.sqlite else {
            return Err(error);
        };
        let reason = match sqlite.code {
            rusqlite::ErrorCode::DatabaseBusy => "SQLITE_BUSY",
            rusqlite::ErrorCode::DatabaseLocked => "SQLITE_LOCKED",
            code => {
                eprintln!(
                    "SuproWire {step}: SQLite {code:?} ({}).",
                    sqlite.extended_code
                );
                return Err(error);
            }
        };
        // Log only a static operation and result codes. Never include SQL,
        // paths, values or SQLite's user-controlled error strings.
        if self
            .warned
            .is_none_or(|last| last.elapsed() >= Duration::from_secs(30))
        {
            eprintln!(
                "SuproWire {step} deferred: {reason} ({}).",
                sqlite.extended_code
            );
            self.warned = Some(std::time::Instant::now());
        }
        Ok(None)
    }
}

fn active_bindings(conn: &Connection, host: Host, session: Option<&str>) -> Result<Vec<Binding>> {
    let mut stmt = conn.prepare_cached(&format!(
        "{SELECT_ALL} WHERE generation IN active_receivers AND
         ((host=?1 AND (?2 IS NULL OR session=?2)) OR
          (?1='codex' AND host='claude' AND session IS NOT NULL AND route='monitor_unverified') OR
          (?1='codex' AND host='claude' AND session IN (SELECT session FROM desktop_chats)) OR
          ((host='claude' OR session IS NULL) AND EXISTS (SELECT 1 FROM work_routes w WHERE w.generation=bindings.generation
            AND w.host=?1 AND (?2 IS NULL OR w.session=?2))))"
    ))?;
    Ok(stmt
        .query_map(params![host.key(), session], Binding::row)?
        .collect::<rusqlite::Result<_>>()?)
}

// One supervisor per machine. Claude starts a monitor in each interactive
// session. Only a paired chat or the origin of a work conversation may
// hold a mailbox socket. A shared lock always elects a single listener.
pub async fn supervise(host: Host, desktop: bool) -> Result<()> {
    use std::collections::HashMap;
    use tokio::{
        task::JoinHandle,
        time::{interval, sleep},
    };
    let session = if host == Host::Claude {
        if env::var_os(claude_cli::NOTICE).is_some() {
            return Ok(());
        }
        Some(host.session(None)?)
    } else {
        None
    };
    let mut contention = Contention::default();
    let conn = loop {
        if let Some(conn) = contention.check("open bindings", db())? {
            break conn;
        }
        sleep(Duration::from_secs(1)).await;
    };
    // This connection polls once per second. Do not spend the normal
    // three-second write timeout on each poll while sockets are live.
    conn.busy_timeout(Duration::from_millis(50))?;
    let _foreground = match session.as_deref() {
        Some(id) => Some(claude_cli::foreground(id).await?),
        None => None,
    };
    let mut observed = None;
    let mut presence = wake::Presence::default();
    let mailboxes = receiver::worker::Mailboxes::new()?;
    let _guard = if host == Host::Codex {
        let guard = receiver::lock(&receiver::state_dir(None)?.join("daemon.lock"))?;
        // launchd or systemd may start the service after a failed attempt.
        crate::install::clear_service_warning();
        Some(guard)
    } else {
        None
    };
    #[cfg(unix)]
    crate::updates::watch();
    tokio::spawn(crate::attention::supervise(host, session.clone(), desktop));
    // Only one local supervisor refreshes the account directory. Active
    // receivers also follow a rename immediately on socket reconnection.
    tokio::spawn(async {
        let Ok(dir) = receiver::state_dir(None) else {
            return;
        };
        loop {
            sleep(Duration::from_secs(60)).await;
            if let Ok(_lock) = receiver::lock(&dir.join("refresh.lock")) {
                loop {
                    let _ = tokio::time::timeout(Duration::from_secs(20), sync(None)).await;
                    sleep(Duration::from_secs(240)).await;
                }
            }
        }
    });
    struct ReceiverTask {
        task: JoinHandle<()>,
        stop: std::sync::Arc<tokio::sync::Notify>,
        address: String,
    }
    let mut tasks = HashMap::<String, ReceiverTask>::new();
    let mut reports: HashMap<String, JoinHandle<()>> = HashMap::new();
    let mut queues: HashMap<String, JoinHandle<()>> = HashMap::new();
    let mut cleanup: Option<JoinHandle<()>> = None;
    // Keep a single ordered monitor alive across receiver ticks. Fetching a
    // preview must neither delay socket changes nor restart on each tick.
    let monitor = async {
        let Some(session) = session.as_deref() else {
            return std::future::pending().await;
        };
        let mut signalled = None;
        let mut busy = Contention::default();
        let mut poll = interval(Duration::from_secs(1));
        poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        // Claude Desktop names the chat that runs this monitor. A pairing made
        // later in the chat is remembered once it exists.
        let mut chat = env::var("CLAUDE_CODE_HOST_SESSION_ID")
            .ok()
            .filter(|chat| desktop && wake::chat_id(chat));
        loop {
            poll.tick().await;
            // Opening a closed chat is a convenience. It never stops delivery.
            if let Some(id) = &chat {
                match busy.check("Claude Desktop chat", wake::remember(&conn, session, id)) {
                    Ok(Some(true)) => {
                        chat = None;
                        // The service holds the mail of this chat while it is closed.
                        if let Some(home) = env::home_dir()
                            && env::current_exe()
                                .is_ok_and(|exe| exe == home.join(".local/bin/suprowire"))
                        {
                            tokio::spawn(async move {
                                let _ = crate::install::ensure_claude_service(&home).await;
                            });
                        }
                    }
                    Ok(_) => {}
                    Err(e) => {
                        chat = None;
                        eprintln!("SuproWire cannot reopen this Claude Desktop chat: {e}");
                    }
                }
            }
            busy.check(
                "Claude monitor",
                work::wake_claude(&conn, session, desktop, &mut signalled).await,
            )?;
        }
    };
    tokio::pin!(monitor);
    let mut tick = interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        work::supervisor_tick(&mut tick, monitor.as_mut()).await?;
        // Housekeeping must never block the mailbox or its delivery tasks.
        if host == Host::Codex && cleanup.as_ref().is_none_or(JoinHandle::is_finished) {
            match contention.check("queue cleanup", handoff::next_cleanup(&conn)) {
                Ok(Some(Some(item))) => {
                    cleanup = Some(tokio::spawn(async move {
                        if let Err(e) = receiver::worker::run(async move { item.run().await }).await
                        {
                            eprintln!("SuproWire queue cleanup: {e}");
                        }
                    }))
                }
                Ok(Some(None)) => {}
                Ok(None) => continue,
                Err(e) => eprintln!("SuproWire queue cleanup skipped: {e}"),
            }
        }
        // An unavailable or partial scan is not an empty directory.
        // Leave every existing receiver and in-flight task undisturbed.
        let Some(rows) = contention.check(
            "receiver scan",
            active_bindings(&conn, host, session.as_deref()),
        )?
        else {
            continue;
        };
        // A moved address must release the old ledger and socket before its
        // replacement attempts to claim them, even on a single-threaded runtime.
        let retired: Vec<_> = tasks
            .extract_if(|generation, task| {
                task.task.is_finished() || !rows.iter().any(|b| &b.generation == generation)
            })
            .collect();
        for (_, ReceiverTask { task, .. }) in retired {
            task.abort();
            let _ = task.await;
        }
        reports.retain(|_, task| !task.is_finished());
        queues.retain(|_, task| !task.is_finished());
        for binding in rows {
            if binding.reporting {
                reports
                    .entry(binding.generation.clone())
                    .or_insert_with(|| {
                        let reporter = binding.clone();
                        tokio::spawn(async move {
                            if receiver::worker::run(async move { reporter.report().await })
                                .await
                                .is_err()
                            {
                                sleep(Duration::from_secs(30)).await;
                            }
                        })
                    });
            }
            // A rename preserves the generation but changes the WebSocket
            // routing tag. Drain any active handoff and reopen on the new tag.
            if let Some(running) = tasks.get(&binding.generation)
                && (binding.paused || running.address != binding.agent)
            {
                running.stop.notify_one();
            }
            if binding.paused {
                continue;
            }
            // The one Codex daemon also drains replies received by a Claude
            // socket. It need not own that socket or the main delivery lock.
            if host == Host::Codex
                && !queues.contains_key(&binding.generation)
                && let Some((mid, session)) = contention
                    .check("work queue", handoff::pending(&conn, &binding.generation))?
                    .flatten()
            {
                let queue = binding.clone();
                let agent = queue.agent.clone();
                queues.insert(
                    binding.generation.clone(),
                    tokio::spawn(async move {
                        let notice = mid.clone();
                        if let Err(e) = receiver::worker::run(async move {
                            receiver::deliver_work(&queue, &notice, &session).await
                        })
                        .await
                        {
                            eprintln!("SuproWire {agent} work notice {mid}: {e}");
                            if e.code == "codex_pending" {
                                // Back off without holding the session or mailbox lock.
                                sleep(Duration::from_secs(10)).await;
                            }
                        }
                    }),
                );
            }
            let spool =
                binding.host == Host::Claude && session.as_deref() != Some(&binding.session);
            // A live terminal or Desktop monitor owns its session. Hand back
            // the socket even if the daemon was already listening at startup.
            if spool && !binding.session.is_empty() && claude_cli::occupied(&binding.session)? {
                if let Some(task) = tasks.get(&binding.generation) {
                    task.stop.notify_one();
                }
                continue;
            }
            // Claude Desktop starts a closed chat when it is opened. Its
            // monitor then takes the mail that this service holds.
            if host == Host::Codex
                && spool
                && let Err(e) = contention.check(
                    "Claude Desktop chat",
                    wake::attempt(&conn, &binding.session, &mut presence).await,
                )
            {
                eprintln!(
                    "SuproWire {}: cannot open Claude Desktop: {e}",
                    binding.agent
                );
            }
            if spool && !tasks.contains_key(&binding.generation) && claude_cli::deferred(&binding) {
                continue;
            }
            if binding.host == Host::Claude
                && !spool
                && !desktop
                && observed.as_ref() != Some(&binding.generation)
            {
                if contention
                    .check("Claude profile", claude_cli::remember(&conn, &binding))?
                    .is_none()
                {
                    continue;
                }
                observed = Some(binding.generation.clone());
                if let Some(home) = env::home_dir()
                    && env::current_exe()? == home.join(".local/bin/suprowire")
                {
                    // Report service availability through status. Do not write
                    // setup diagnostics into the terminal at every reload.
                    tokio::spawn(async move {
                        let _ = crate::install::ensure_claude_service(&home).await;
                    });
                }
            }
            tasks.entry(binding.generation.clone()).or_insert_with(|| {
                let stop = std::sync::Arc::new(tokio::sync::Notify::new());
                let signal = stop.clone();
                let address = binding.agent.clone();
                let task = mailboxes.handle().spawn(async move {
                    if let Err(e) = receiver::paired(&binding, desktop, spool, signal).await {
                        if e.code == "receiver_stopped" {
                            return;
                        }
                        // A previous Claude monitor or the server may still be releasing a socket.
                        let retry = if e.code == "in_use" || e.status == 409 {
                            1
                        } else {
                            10
                        };
                        if e.status == 410 {
                            let retired = receiver::worker::run(async move {
                                if retire_binding(&binding, &e).await.is_err() {
                                    eprintln!("SuproWire {}: {}", binding.agent, e);
                                    return Ok(false);
                                }
                                Ok(true)
                            })
                            .await;
                            if matches!(retired, Ok(true)) {
                                return;
                            }
                        } else if e.code != "in_use" {
                            eprintln!("SuproWire {}: {}", binding.agent, e);
                        }
                        sleep(Duration::from_secs(retry)).await;
                    }
                });
                ReceiverTask {
                    task,
                    stop,
                    address,
                }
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
    crate::activity::prune(&conn);
    Ok(())
}
