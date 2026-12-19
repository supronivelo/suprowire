//! One writer, reusable read connections and a single snapshot
//! per request. No locks or database handles cross an async suspension point.
use crate::{
    accounts, mailbox,
    protocol::{self, Address, Outcome},
};
use rusqlite::{Connection, OpenFlags, TransactionBehavior, backup::Backup};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};
use suprowire::{Error, Result, attachment, files};

fn connect(path: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_NOFOLLOW
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA trusted_schema=OFF;")?;
    Ok(db)
}

/// 3.0 baseline. A 2.4 database (version 12) converts once.
const SCHEMA: i64 = 13;

pub fn initialize(path: &Path, create: bool) -> Result<Connection> {
    if !create && !path.is_file() {
        return Err(Error::new(404, "not_found", "Database does not exist."));
    }
    files::mkdir(files::parent(path))?;
    // SQLite takes its sidecar permissions from the database file.
    files::open(path, true)?;
    let mut db = connect(path)?;
    let id: i64 = db.query_row("PRAGMA application_id", [], |r| r.get(0))?;
    let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if id == 0x41524c59 && matches!(version, 12 | SCHEMA) {
        if version != SCHEMA {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            match tx.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? {
                12 => tx.execute_batch(crate::schema::FROM_2_4)?,
                SCHEMA => {}
                _ => return Err(Error::invalid("schema version")),
            }
            tx.execute_batch(crate::schema::CURRENT)?;
            tx.execute_batch(&format!("PRAGMA user_version={SCHEMA};"))?;
            tx.commit()?;
        }
        return Ok(db);
    }
    if id == 0x41524c59 {
        return Err(Error::local(
            "incompatible_database",
            "This database predates SuproWire 2.4. Upgrade it with a 2.4 server first, then start 3.0.",
        ));
    }
    if id != 0
        || version != 0
        || db
            .prepare("SELECT 1 FROM sqlite_schema LIMIT 1")?
            .exists([])?
    {
        return Err(Error::local(
            "incompatible_database",
            "Unrecognized database or schema version.",
        ));
    }
    db.execute_batch("PRAGMA journal_mode=WAL;")?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute_batch(crate::schema::CURRENT)?;
    tx.execute_batch(&format!(
        "PRAGMA application_id=0x41524C59; PRAGMA user_version={SCHEMA};"
    ))?;
    tx.commit()?;
    Ok(db)
}

pub fn backup(source: &Connection, destination: &Path) -> Result<()> {
    let parent = files::parent(destination);
    files::mkdir(parent)?;
    let temp = tempfile::Builder::new()
        .prefix(".suprowire-backup-")
        .tempfile_in(parent)?;
    {
        let mut target = connect(temp.path())?;
        Backup::new(source, &mut target)?.run_to_completion(128, Duration::from_millis(5), None)?;
        target.execute_batch("PRAGMA journal_mode=DELETE;")?;
        if target.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0))? != "ok" {
            return Err(Error::new(
                500,
                "invalid_backup",
                "Backup verification failed.",
            ));
        }
    }
    files::publish(&temp, destination)?;
    Ok(())
}

pub struct Store {
    path: PathBuf,
    writer: Mutex<Connection>,
    readers: Mutex<Vec<Connection>>,
}

impl Store {
    pub fn new(path: PathBuf, writer: Connection) -> Self {
        Self {
            path,
            writer: Mutex::new(writer),
            readers: Mutex::default(),
        }
    }

    fn read<T>(&self, f: impl FnOnce(&mut Connection) -> Result<T>) -> Result<T> {
        let cached = self.readers.lock().unwrap().pop();
        let mut db = match cached {
            Some(db) => db,
            None => {
                let db = connect(&self.path)?;
                db.execute_batch("PRAGMA query_only=ON;")?;
                db
            }
        };
        let res = f(&mut db);
        let mut pool = self.readers.lock().unwrap();
        if pool.len() < 4 {
            pool.push(db);
        }
        res
    }

    pub fn observe(
        &self,
        key: &str,
        client: &str,
        pairing: Option<&str>,
        computer: Option<&str>,
    ) -> Result<()> {
        let mut writer = self.writer.lock().unwrap();
        let tx = writer.transaction_with_behavior(TransactionBehavior::Immediate)?;
        accounts::observe(&tx, key, client, pairing, computer)?;
        tx.commit()?;
        Ok(())
    }

    pub fn subscriber(&self, key: &str) -> Result<Address> {
        self.read(|db| {
            let agent = accounts::authenticate(db, key)?;
            Ok((agent.namespace, agent.address))
        })
    }

    // Recheck the key inside the transaction, even if it was valid when the
    // upload started. A revoked agent must not be able to finish a transfer.
    pub fn upload_file(&self, key: &str, meta: &attachment::Upload, bytes: &[u8]) -> Result<Value> {
        let mut writer = self.writer.lock().unwrap();
        let tx = writer.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let agent = accounts::authenticate(&tx, key)?;
        let result = mailbox::upload_file(&tx, &agent, meta, bytes)?;
        tx.commit()?;
        Ok(result)
    }

    pub fn get_file(&self, key: &str, id: &str) -> Result<(Value, Vec<u8>)> {
        self.read(|db| {
            let tx = db.transaction()?;
            let agent = accounts::authenticate(&tx, key)?;
            let file = mailbox::get_attachment(&tx, &agent, id, false)?;
            tx.commit()?;
            Ok(file)
        })
    }

    pub fn call(&self, key: &str, action: &str, args: Value) -> Result<Outcome> {
        if action == "upload_image" {
            // Validate before taking the global writer, then recheck the key,
            // idempotency and quotas together at commit time.
            self.subscriber(key)?;
            let image: mailbox::ImageUpload =
                serde_json::from_value(args).map_err(|_| Error::invalid("request"))?;
            let save = image.prepare()?;
            let mut writer = self.writer.lock().unwrap();
            let tx = writer.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let agent = accounts::authenticate(&tx, key)?;
            let data = save(&tx, &agent)?;
            tx.commit()?;
            return Ok(Outcome {
                data,
                recipient: None,
            });
        }
        let readonly = matches!(
            action,
            "me" | "agents" | "inbox" | "thread" | "delivery" | "get_image"
        ) || (matches!(action, "identity" | "keys")
            && args.get("public_key").is_none());
        let run = |db: &mut Connection| {
            let tx = db.transaction_with_behavior(if readonly {
                TransactionBehavior::Deferred
            } else {
                TransactionBehavior::Immediate
            })?;
            let outcome = protocol::call(&tx, key, action, args)?;
            tx.commit()?;
            Ok(outcome)
        };
        if readonly {
            self.read(run)
        } else {
            run(&mut self.writer.lock().unwrap())
        }
    }
}
