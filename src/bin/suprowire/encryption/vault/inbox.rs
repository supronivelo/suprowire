//! Incoming notifications do not need to commit the local history cache.
//! Keep outstanding facts visible to the next page until the same checked
//! inserts have committed. Key creation, trust changes and sends stay atomic.
use super::{Client, Connection, Result, crypto, database, params};
use crate::receiver::worker::Writes;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

#[derive(Clone, Copy, Eq, PartialEq, Hash)]
pub(in crate::encryption) enum Table {
    Authenticated,
    Conversation,
    Descriptor,
}

#[derive(PartialEq)]
pub(in crate::encryption) enum Fact {
    Digest(String),
    Conversation(i64, String),
    Descriptor(String),
}

impl Fact {
    pub(in crate::encryption) fn save(&self, db: &Connection, id: &str) -> Result<()> {
        let changed = match self {
            Self::Digest(digest) => db.execute(
                "INSERT INTO authenticated VALUES(?,?)
                 ON CONFLICT(id) DO UPDATE SET digest=excluded.digest WHERE digest=excluded.digest",
                params![id, digest],
            )?,
            Self::Conversation(peer, subject) => {
                return super::save_conversation(db, id, *peer, subject, None);
            }
            Self::Descriptor(value) => db.execute(
                "INSERT INTO descriptors VALUES(?,?)
                 ON CONFLICT(id) DO UPDATE SET value=value WHERE value=excluded.value",
                params![id, value],
            )?,
        };
        if changed != 1 {
            return Err(crypto::invalid());
        }
        Ok(())
    }
}

type Key = (Table, String);

#[derive(Default)]
struct Pending {
    entries: HashMap<Key, Arc<Fact>>,
    batch: Vec<(Key, Arc<Fact>)>,
}

#[derive(Clone, Default)]
pub(in crate::encryption) struct History(Arc<Mutex<Pending>>);

impl History {
    pub(in crate::encryption) fn get(&self, table: Table, id: &str) -> Option<Arc<Fact>> {
        self.0
            .lock()
            .unwrap()
            .entries
            .get(&(table, id.to_owned()))
            .cloned()
    }

    pub(in crate::encryption) fn stage(&self, id: &str, fact: Fact) -> Result<()> {
        let table = match fact {
            Fact::Digest(_) => Table::Authenticated,
            Fact::Conversation(_, _) => Table::Conversation,
            Fact::Descriptor(_) => Table::Descriptor,
        };
        let key = (table, id.to_owned());
        let mut pending = self.0.lock().unwrap();
        if let Some(prior) = pending.entries.get(&key) {
            return if **prior == fact {
                Ok(())
            } else {
                Err(crypto::invalid())
            };
        }
        let fact = Arc::new(fact);
        pending.entries.insert(key.clone(), fact.clone());
        pending.batch.push((key, fact));
        Ok(())
    }

    pub(in crate::encryption) async fn save(&self, client: &Client, writes: &Writes) -> Result<()> {
        let batch = std::mem::take(&mut self.0.lock().unwrap().batch);
        if batch.is_empty() {
            return Ok(());
        }
        let client = client.clone();
        let cache = self.clone();
        writes
            .save(move || {
                let mut db = database(&client)?;
                let tx = db.transaction()?;
                for ((_, id), fact) in &batch {
                    fact.save(&tx, id)?;
                }
                tx.commit()?;
                let mut pending = cache.0.lock().unwrap();
                for (key, _) in &batch {
                    pending.entries.remove(key);
                }
                Ok(())
            })
            .await
    }
}
