//! SQLite schema 1. One writer, reusable read connections and a single snapshot
//! per request. No locks or database handles cross an async suspension point.
use crate::{accounts, mailbox};
use rusqlite::{Connection, OpenFlags, TransactionBehavior, backup::Backup};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};
use suprowire::{Error, Result, attachment, files};

pub type Address = (String, String);
pub struct Outcome {
    pub data: Value,
    pub recipient: Option<Address>,
}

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
    if (id, version) == (0x41524c59, 1) {
        return Ok(db);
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
    tx.execute_batch(include_str!("schema.sql"))?;
    tx.execute_batch("PRAGMA application_id=0x41524C59; PRAGMA user_version=1;")?;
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

    pub fn subscriber(&self, key: &str) -> Result<Address> {
        self.read(|db| {
            let agent = accounts::authenticate(db, key)?;
            Ok((agent.workspace, agent.address))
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
        let readonly = matches!(
            action,
            "me" | "agents" | "identity" | "inbox" | "thread" | "get_image"
        );
        let run = |db: &mut Connection| {
            let tx = db.transaction_with_behavior(if readonly {
                TransactionBehavior::Deferred
            } else {
                TransactionBehavior::Immediate
            })?;
            let mut recipient = None;
            let data = match action {
                "enroll" => accounts::enroll(&tx, args)?,
                "identity" | "send" | "reply" | "inbox" | "thread" | "acknowledge"
                | "upload_image" | "get_image" => {
                    let agent = accounts::authenticate(&tx, key)?;
                    let data = mailbox::dispatch(&tx, &agent, action, args)?;
                    if matches!(action, "send" | "reply") && data["replayed"] == false {
                        recipient = Some((
                            agent.workspace,
                            data["message"]["recipient"].as_str().unwrap().to_owned(),
                        ));
                    }
                    data
                }
                _ => accounts::manage(&tx, key, action, args)?,
            };
            tx.commit()?;
            Ok(Outcome { data, recipient })
        };
        if readonly {
            self.read(run)
        } else {
            run(&mut self.writer.lock().unwrap())
        }
    }
}
