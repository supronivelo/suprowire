//! Create a reply route for an explicit send. No host session, inbox or
//! delegated management key is assigned to the project sender.
use super::{
    Binding, Host, allocate, bad_response, db, path_str, positive_id, profile, project, receiver,
    work, wrong_identity,
};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::path::Path;
use suprowire::{Address, Error, Result, files, fingerprint};
use uuid::Uuid;

fn unavailable() -> Error {
    Error::local(
        "no_project_sender",
        "No authorized sender for this recipient in this project.",
    )
}

fn matches_contact(address: &str, to: &str) -> bool {
    Address::parse(address).is_some_and(|a| {
        address == to || a.agent == to || to.split_once(':') == Some((a.owner, a.agent))
    })
}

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
            self.check(&client.url, &info)?;
            if info["contacts"]
                .as_array()
                .ok_or_else(bad_response)?
                .iter()
                .any(|c| c["agent"].as_str().is_some_and(|a| matches_contact(a, to)))
            {
                return Ok((path.clone(), fingerprint(&json!(client.token)), info));
            }
        }

        // A private sender can reach only this owner's active addresses.
        // Check before registration so typos and inaccessible contacts cost no slots.
        let owner = profile::load(Path::new(self.owner.as_ref().ok_or_else(unavailable)?))?;
        let me = owner.call("me", json!({})).await?;
        self.check(&owner.url, &me)?;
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

        let suffix = fingerprint(&json!([
            self.device,
            root,
            self.namespace,
            host.key(),
            "work"
        ]));
        let name = format!("{}-{}", host.key(), &suffix[..10]);
        let path = allocate(host, root, Some(&self.namespace), Some(&name), false).await?;
        let client = profile::load(Path::new(&path))?;
        let info = client.call("suprowire_identity", json!({})).await?;
        self.check(&client.url, &info)?;
        if info["visibility"] != "private" {
            return Err(wrong_identity());
        }
        Ok((path, fingerprint(&json!(client.token)), info))
    }
}

pub(super) async fn sender(host: Host, to: &str) -> Result<Binding> {
    let file = files::receiver_file(&receiver::state_dir(None)?.join("pairing.lock"))?;
    let _guard = tokio::task::spawn_blocking(move || {
        file.lock()?;
        Ok::<_, std::io::Error>(file)
    })
    .await??;
    let mut conn = db()?;
    // Two simultaneous first sends must share the same sender.
    match work::project_sender(&conn, host, None, Some(to)) {
        Err(e) if e.code == "no_project_sender" => {}
        other => return other,
    }
    let namespace = Address::parse(to).map(|a| a.namespace);
    let account = conn
        .query_row(
            "SELECT namespace,namespace_id,origin,username,owner,
         CASE ?1 WHEN 'codex' THEN codex ELSE claude END,device FROM accounts CROSS JOIN setup
         WHERE namespace=?2 OR (?2 IS NULL AND preferred=1)",
            params![host.key(), namespace],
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
        .optional()?
        .ok_or_else(unavailable)?;
    let project = project()?;
    let root = path_str(&project)?;
    // An explicit disconnect or recovery is never permission to reactivate.
    if conn
        .prepare(
            "SELECT 1 FROM bindings WHERE project=? AND host=? AND namespace=?
            AND state IN ('off','disabled')",
        )?
        .exists(params![root, host.key(), account.namespace])?
    {
        return Err(unavailable());
    }
    let (path, credential, info) = account.sender(host, root, to).await?;
    let agent = info["agent"].as_str().ok_or_else(bad_response)?;
    let generation = Uuid::new_v4().to_string();
    let tx = conn.transaction()?;
    let added = tx.execute(
        "INSERT INTO bindings(project,host,profile,origin,namespace,agent,generation,credential,state,namespace_id,agent_id,visibility)
         VALUES(?,?,?,?,?,?,?,?,'waiting',?,?,?) ON CONFLICT(origin,agent) DO NOTHING",
        params![
            root, host.key(), path, account.origin, account.namespace, agent, generation,
            credential, positive_id(&info, "namespace_id")?, positive_id(&info, "agent_id")?,
            info["visibility"].as_str().ok_or_else(bad_response)?
        ],
    )?;
    if added != 1 {
        return Err(unavailable());
    }
    tx.execute("INSERT INTO work_senders VALUES(?)", [&generation])?;
    tx.commit()?;
    work::by_generation(&conn, &generation)
}
