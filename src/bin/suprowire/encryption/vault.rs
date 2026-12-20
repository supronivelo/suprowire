//! One local vault per mailbox credential and origin. Nothing in this store
//! is uploaded as a backup. Never keep a database transaction across an await.
pub(super) mod inbox;
use super::{
    crypto::{self, Identity, Secret},
    *,
};
use inbox::{Fact, History, Table};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use std::io::{Read, Write};
use suprowire::{files, fingerprint, sha256};

pub struct Vault {
    pub db: Connection,
    pub me: Identity,
    pub cloud: bool,
    pub(super) inbox: Option<History>,
}

fn database_path(client: &Client) -> Result<std::path::PathBuf> {
    #[cfg(not(test))]
    let dir = crate::receiver::state_dir(None)?.join("keys");
    #[cfg(test)]
    let dir = {
        thread_local! { static STATE: tempfile::TempDir = tempfile::tempdir().unwrap(); }
        STATE.with(|dir| dir.path().join("keys"))
    };
    files::mkdir(&dir)?;
    let info = dir.symlink_metadata()?;
    if !info.is_dir() || !files::private(&info) {
        return Err(Error::local(
            "unsafe_path",
            "Use a private key directory (0700).",
        ));
    }
    Ok(dir.join(format!(
        "{}.db",
        fingerprint(&json!([client.identity(), client.token]))
    )))
}

fn database(client: &Client) -> Result<Connection> {
    let file = database_path(client)?;
    let db = files::database(&file, files::Database::Private)?;
    db.execute_batch("PRAGMA trusted_schema=OFF;
        CREATE TABLE IF NOT EXISTS secrets (fingerprint TEXT PRIMARY KEY, material BLOB NOT NULL, active INTEGER UNIQUE);
        CREATE TABLE IF NOT EXISTS mailbox (singleton INTEGER PRIMARY KEY CHECK(singleton=1), agent_id INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS pins (scope TEXT PRIMARY KEY, digest TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS authenticated (id TEXT PRIMARY KEY, digest TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS conversations (tid TEXT PRIMARY KEY, peer INTEGER NOT NULL, subject TEXT NOT NULL, routing TEXT);
        CREATE TABLE IF NOT EXISTS attempts (kind TEXT NOT NULL, request TEXT NOT NULL, digest TEXT NOT NULL, value TEXT NOT NULL, PRIMARY KEY(kind,request));
        CREATE TABLE IF NOT EXISTS descriptors (id TEXT PRIMARY KEY, value TEXT NOT NULL);")?;
    Ok(db)
}

fn load(db: &Connection, digest: Option<&str>) -> Result<Option<Secret>> {
    let raw: Option<Vec<u8>> = db
        .query_row(
            "SELECT material FROM secrets
         WHERE CASE WHEN ?1 IS NULL THEN active=1 ELSE fingerprint=?1 END",
            [digest],
            |r| r.get(0),
        )
        .optional()?;
    raw.map(|raw| {
        raw.try_into()
            .map(Secret::new)
            .map_err(|_| crypto::invalid())
    })
    .transpose()
}

fn save(db: &Connection, secret: &Secret, active: bool) -> Result<Identity> {
    let me = Identity::from_secret(secret)?;
    db.execute(
        "INSERT INTO secrets(fingerprint,material,active) VALUES(?,?,?)
         ON CONFLICT(fingerprint) DO UPDATE SET active=coalesce(excluded.active,active)",
        params![sha256(&me.public), &secret[..], active.then_some(1)],
    )?;
    Ok(me)
}

pub fn changed() -> Error {
    Error::local(
        "key_changed",
        "The contact's key changed. Compare fingerprints outside SuproWire before using 'suprowire keys trust'.",
    )
}

impl Vault {
    pub fn open(c: &Client) -> Result<Self> {
        let mut db = database(c)?;
        let me = if let Some(seed) = load(&db, None)? {
            Identity::from_secret(&seed)?
        } else {
            // Serialize first use and recheck after acquiring the write lock.
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let me = if let Some(seed) = load(&tx, None)? {
                Identity::from_secret(&seed)?
            } else {
                save(&tx, &Secret::new(crypto::random()?), true)?
            };
            tx.commit()?;
            me
        };
        Ok(Self {
            db,
            me,
            inbox: None,
            cloud: crate::workspace::tenant(c.endpoint()).is_ok(),
        })
    }

    // A restore or rotation can run in another client while we listen.
    pub(super) fn refresh_identity(&mut self) -> Result<()> {
        if !self
            .db
            .prepare_cached("SELECT 1 FROM secrets WHERE active=1 AND fingerprint=?")?
            .exists([sha256(&self.me.public)])?
        {
            self.me = Identity::from_secret(&load(&self.db, None)?.ok_or_else(crypto::invalid)?)?;
        }
        Ok(())
    }

    pub fn archived(&self, pk: &str) -> Result<Identity> {
        let seed = load(&self.db, Some(&sha256(pk)))?.ok_or_else(|| {
            Error::local("missing_key", "This message needs an earlier recovery key.")
        })?;
        Identity::from_secret(&seed)
    }

    pub fn bind(&self, id: i64) -> Result<()> {
        if self
            .db
            .prepare_cached("SELECT 1 FROM mailbox WHERE singleton=1 AND agent_id=?")?
            .exists([id])?
        {
            return Ok(());
        }
        if self.db.execute(
            "INSERT INTO mailbox VALUES(1,?)
             ON CONFLICT(singleton) DO UPDATE SET agent_id=excluded.agent_id
             WHERE agent_id=excluded.agent_id",
            [id],
        )? != 1
        {
            return Err(crypto::invalid());
        }
        Ok(())
    }

    // Pin both the immutable ID across renames and the name across reuse.
    pub fn pin(&mut self, peer: i64, address: &str, key: &str, approve: bool) -> Result<()> {
        self.pin_scopes(peer, address, true, key, approve)
    }

    fn pin_scopes(
        &mut self,
        peer: i64,
        address: &str,
        current: bool,
        key: &str,
        approve: bool,
    ) -> Result<()> {
        let digest = sha256(key);
        let alias = format!("address:{address}");
        // Check both pins in one read snapshot. Creating a missing pin or
        // explicitly changing trust still requires the original transaction.
        if !approve
            && self
                .db
                .prepare_cached(
                    "SELECT 1 WHERE EXISTS(SELECT 1 FROM pins WHERE scope=?1 AND digest=?3)
             AND EXISTS(SELECT 1 FROM pins WHERE scope=?2 AND digest=?3)",
                )?
                .exists(params![format!("id:{peer}"), alias, digest])?
        {
            return Ok(());
        }
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        // A claimed rename must never bypass a pin already held for the
        // signed address. Do not create a new alias pin for a retired name.
        if !current
            && tx
                .prepare_cached("SELECT 1 FROM pins WHERE scope=? AND digest<>?")?
                .exists(params![alias, digest])?
        {
            return Err(changed());
        }
        let id = std::iter::once(format!("id:{peer}"));
        for scope in id.chain(current.then_some(alias)) {
            if tx.execute(
                "INSERT INTO pins VALUES(?,?)
                 ON CONFLICT(scope) DO UPDATE SET digest=excluded.digest
                 WHERE ? OR digest=excluded.digest",
                params![scope, digest, approve],
            )? != 1
            {
                return Err(changed());
            }
        }
        tx.commit()?;
        Ok(())
    }

    // A fingerprint change must not invalidate previously authenticated
    // history or allow a retired key to authorize a different message.
    pub fn authenticate(
        &mut self,
        peer: i64,
        address: &str,
        current: bool,
        key: &str,
        mid: &str,
        body: &str,
    ) -> Result<()> {
        let digest = sha256(body);
        if let Some(prior) = self
            .inbox
            .as_ref()
            .and_then(|i| i.get(Table::Authenticated, mid))
        {
            return if *prior == Fact::Digest(digest) {
                Ok(())
            } else {
                Err(crypto::invalid())
            };
        }
        let known: Option<String> = self
            .db
            .query_row("SELECT digest FROM authenticated WHERE id=?", [mid], |r| {
                r.get(0)
            })
            .optional()?;
        if let Some(known) = known {
            return if known == digest {
                Ok(())
            } else {
                Err(crypto::invalid())
            };
        }
        self.pin_scopes(peer, address, current, key, false)?;
        if let Some(cache) = &self.inbox {
            return cache.stage(mid, Fact::Digest(digest));
        }
        Fact::Digest(digest).save(&self.db, mid)
    }

    pub fn confirmed(&self, key: &str, mid: &str, digest: &str) -> Result<()> {
        // Keep only enough to fetch and verify the original receipt.
        self.db.execute(
            "UPDATE attempts SET value=? WHERE kind='message' AND request=?",
            params![json!({"sealed_id":mid,"confirmed":digest}).to_string(), key],
        )?;
        Ok(())
    }

    pub fn attempt(
        &self,
        kind: &str,
        key: &str,
        hash: &str,
        new: Option<&Value>,
    ) -> Result<Option<Value>> {
        if let Some(value) = new {
            self.db.execute(
                "INSERT OR IGNORE INTO attempts VALUES(?,?,?,?)",
                params![kind, key, hash, value.to_string()],
            )?;
        }
        let row: Option<(String, String)> = self
            .db
            .query_row(
                "SELECT digest,value FROM attempts WHERE kind=? AND request=?",
                params![kind, key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((prior, serialized)) = row else {
            return Ok(None);
        };
        if prior != hash {
            return Err(Error::new(
                409,
                "idempotency_conflict",
                "SuproWire rejected the request (409, idempotency_conflict).",
            ));
        }
        Ok(Some(
            serde_json::from_str(&serialized).map_err(|_| crypto::invalid())?,
        ))
    }

    pub fn conversation(&self, tid: &str, peer: i64) -> Result<Option<(String, Option<String>)>> {
        if let Some(prior) = self
            .inbox
            .as_ref()
            .and_then(|i| i.get(Table::Conversation, tid))
        {
            return match &*prior {
                Fact::Conversation(id, subject) if *id == peer => Ok(Some((subject.clone(), None))),
                _ => Err(crypto::invalid()),
            };
        }
        let row: Option<(i64, String, Option<String>)> = self
            .db
            .query_row(
                "SELECT peer,subject,routing FROM conversations WHERE tid=?",
                [tid],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        match row {
            Some((prior, subject, tag)) if prior == peer => Ok(Some((subject, tag))),
            Some(_) => Err(crypto::invalid()),
            None => Ok(None),
        }
    }

    pub fn remember(
        &self,
        tid: &str,
        peer: i64,
        subject: &str,
        routing: Option<&str>,
    ) -> Result<()> {
        if let Some(cache) = &self.inbox
            && routing.is_none()
        {
            return cache.stage(tid, Fact::Conversation(peer, subject.to_owned()));
        }
        save_conversation(&self.db, tid, peer, subject, routing)
    }
}

fn save_conversation(
    db: &Connection,
    tid: &str,
    peer: i64,
    subject: &str,
    routing: Option<&str>,
) -> Result<()> {
    if db.execute(
        "INSERT INTO conversations VALUES(?,?,?,?)
             ON CONFLICT(tid) DO UPDATE SET subject=subject
             WHERE peer=excluded.peer AND routing IS excluded.routing",
        params![tid, peer, subject, routing],
    )? != 1
    {
        return Err(crypto::invalid());
    }
    Ok(())
}

#[derive(clap::Subcommand)]
pub enum Keys {
    /// Save this mailbox's secret recovery file locally. Keep it offline.
    Backup {
        #[arg(long)]
        out: std::path::PathBuf,
    },
    /// Recover history for this same mailbox from a private file.
    Restore {
        #[arg(long)]
        from: std::path::PathBuf,
    },
    /// Show your fingerprint, or a contact's current fingerprint for comparison.
    Fingerprint { address: Option<String> },
    /// Accept a specific independently verified fingerprint for a contact.
    Trust {
        address: String,
        fingerprint: String,
    },
}

pub async fn manage(c: &Client, action: Keys) -> Result<Value> {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
    use zeroize::Zeroizing;
    if let Keys::Restore { from } = action {
        let mut buf = Zeroizing::new(Vec::new());
        files::open(&from, false)?
            .take(1025)
            .read_to_end(&mut buf)?;
        if buf.len() > 1024 {
            return Err(Error::invalid("recovery file"));
        }
        let backup: Value =
            serde_json::from_slice(&buf).map_err(|_| Error::invalid("recovery file"))?;
        let seed = Secret::new(crypto::bytes(string(&backup, "secret")?)?);
        let digest = sha256(Identity::from_secret(&seed)?.public);
        let record = c.raw_call("suprowire_keys", json!({})).await?;
        let agent = number(&record, "agent_id")?;
        if backup["format"] != "suprowire-sw1"
            || backup["origin"] != sha256(c.identity())
            || backup["agent_id"] != agent
            || backup["fingerprint"] != digest
        {
            return Err(Error::invalid("recovery file for this mailbox"));
        }
        let active = record["public_key"]
            .as_str()
            .is_some_and(|p| sha256(p) == digest);
        let mut db = database(c)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if active {
            tx.execute("UPDATE secrets SET active=NULL", [])?;
            tx.execute("INSERT OR IGNORE INTO mailbox VALUES(1,?)", [agent])?;
        }
        save(&tx, &seed, active)?;
        tx.commit()?;
        return Ok(json!({"restored":true,"history_only":!active,"agent":record["agent"]}));
    }
    let mut vault = Vault::open(c)?;
    // Bound profiles can still be backed up after a move or revocation,
    // without an available network connection.
    if let Keys::Backup { out } = action {
        let agent: i64 = vault
            .db
            .query_row("SELECT agent_id FROM mailbox", [], |row| row.get(0))
            .optional()?
            .ok_or_else(|| {
                Error::local(
                    "unbound_identity",
                    "Run contacts with this profile before the first backup.",
                )
            })?;
        let digest = sha256(&vault.me.public);
        let seed = load(&vault.db, Some(&digest))?.ok_or_else(crypto::invalid)?;
        let mut temp = tempfile::Builder::new()
            .prefix(".suprowire-")
            .tempfile_in(files::parent(&out))?;
        let secret = Zeroizing::new(B64.encode(seed.as_ref()));
        writeln!(
            temp,
            "{}",
            json!({"format":"suprowire-sw1","origin":sha256(c.identity()),"agent_id":agent,"fingerprint":digest,"secret":*secret})
        )?;
        files::publish(&temp, &out)?;
        return Ok(json!({"saved":true,"agent_id":agent,"fingerprint":digest}));
    }
    let address = match &action {
        Keys::Trust { address, .. }
        | Keys::Fingerprint {
            address: Some(address),
        } => Some(address),
        _ => None,
    };
    let mut args = json!({"public_key":vault.me.public});
    if let Some(to) = address {
        if Address::parse(to).is_none() {
            return Err(Error::invalid("full address"));
        }
        args["to"] = json!(to);
    }
    let record = c.raw_call("suprowire_keys", args).await?;
    own(&vault, &record)?;
    if let Some(to) = address {
        let (id, addr, pk) = contact(c, &record, Some(to))?;
        let digest = sha256(pk);
        let approve = if let Keys::Trust { fingerprint, .. } = &action {
            if fingerprint != &digest {
                return Err(Error::invalid("contact fingerprint"));
            }
            vault.pin(id, addr, pk, true)?;
            true
        } else {
            false
        };
        return Ok(json!({"agent":addr,"fingerprint":digest,"accepted":approve}));
    }
    let digest = sha256(&vault.me.public);
    Ok(json!({"agent":record["agent"],"fingerprint":digest}))
}

// Take a consistent snapshot, including pins, conversations and pending sends.
// The caller publishes it only after the server confirms the credential change.
pub fn copy_for_rotation(
    previous: &Client,
    next: &Client,
    record: &Value,
    committed: bool,
) -> Result<Option<(tempfile::NamedTempFile, std::path::PathBuf)>> {
    let mismatch = || {
        Error::local(
            "rotation_keys",
            "The local keys do not match this active mailbox. Check the profile and recovery file.",
        )
    };
    if previous.identity() != next.identity() || previous.token == next.token {
        return Err(mismatch());
    }
    let open = |path: &std::path::Path| -> Result<Connection> {
        let db = files::database(path, files::Database::PrivateReadOnly)?;
        db.execute_batch("PRAGMA trusted_schema=OFF;")?;
        Ok(db)
    };
    let verify = |db: &Connection| -> Result<()> {
        let agent: Option<i64> = db
            .query_row("SELECT agent_id FROM mailbox WHERE singleton=1", [], |r| {
                r.get(0)
            })
            .optional()?;
        let secret = load(db, None)?.ok_or_else(mismatch)?;
        if agent != Some(number(record, "agent_id")?)
            || record["public_key"] != Identity::from_secret(&secret)?.public
            || db.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0))? != "ok"
        {
            return Err(mismatch());
        }
        Ok(())
    };
    // A previous attempt may have published the vault just before a crash.
    // Never open an existing destination for writing, even on a retry.
    let path = database_path(next)?;
    if path.is_symlink() || path.try_exists()? {
        if !committed {
            return Err(mismatch());
        }
        verify(&open(&path)?)?;
        return Ok(None);
    }
    let source = open(&database_path(previous)?)?;
    let temp = tempfile::Builder::new()
        .prefix(".suprowire-")
        .tempfile_in(files::parent(&path))?;
    {
        let mut target = Connection::open_with_flags(
            temp.path(),
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        target.execute_batch("PRAGMA trusted_schema=OFF;")?;
        rusqlite::backup::Backup::new(&source, &mut target)?.run_to_completion(
            128,
            std::time::Duration::from_millis(5),
            None,
        )?;
        target.execute_batch("PRAGMA journal_mode=DELETE;")?;
        verify(&target)?;
    }
    temp.as_file().sync_all()?;
    Ok(Some((temp, path)))
}
