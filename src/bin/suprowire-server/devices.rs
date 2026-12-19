use crate::{
    accounts::{digest, issue, now_utc, timestamp},
    db::{Connection, OptionalExtension, params},
};
use serde::Deserialize;
use serde_json::{Value, json};
use suprowire::{Address, Error, Result, name, new_token, sha256};

pub fn invite(db: &Connection, ws: &str, owner: &str, agent: &str) -> Result<Value> {
    if !Address::parse(agent).is_some_and(|a| a.owner == owner && a.namespace == ws) {
        return Err(Error::new(
            403,
            "forbidden",
            "Choose one of your own addresses.",
        ));
    }
    let invitation = new_token()?;
    let proof = sha256(&invitation);
    let expires = now_utc() + time::Duration::minutes(10);
    issue(db, &proof)?;
    let changed = db.execute(
        "INSERT INTO device_invitations(agent_id,invitation_hash,source_hash,expires)
         SELECT id,?1,token_hash,?2 FROM agent_directory
         WHERE namespace=?3 AND owner=?4 AND address=?5 AND active=1 AND deleted=0
         ON CONFLICT(agent_id) DO UPDATE SET invitation_hash=excluded.invitation_hash,
           source_hash=excluded.source_hash,expires=excluded.expires",
        params![proof, expires.unix_timestamp(), ws, owner, agent],
    )?;
    if changed == 0 {
        return Err(Error::new(404, "not_found", "Active address not found."));
    }
    Ok(
        json!({"namespace":ws,"agent":agent,"invitation":invitation,"expires_at":timestamp(expires)}),
    )
}

fn available(db: &Connection, proof: &str, namespace: &str, agent: &str) -> Result<(i64, String)> {
    if !name(namespace) || Address::parse(agent).is_none() {
        return Err(Error::invalid("namespace or address"));
    }
    db.query_row(
        "SELECT a.id,a.token_hash FROM device_invitations i JOIN agent_directory a ON a.id=i.agent_id
         WHERE i.invitation_hash=? AND i.expires>? AND a.token_hash=i.source_hash
         AND a.namespace=? AND a.address=? AND a.active=1 AND a.deleted=0",
        params![proof, now_utc().unix_timestamp(), namespace, agent],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
    )
    .optional()?
    .ok_or_else(|| {
        Error::new(
            403,
            "invalid_invitation",
            "Device invitation unavailable or expired.",
        )
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Scope {
    namespace: String,
    agent: String,
}

pub fn check(db: &Connection, proof: &str, args: Value) -> Result<Value> {
    let Scope { namespace, agent } =
        serde_json::from_value(args).map_err(|_| Error::invalid("device invitation"))?;
    available(db, proof, &namespace, &agent)?;
    Ok(json!({"namespace":namespace,"agent":agent}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Redemption {
    namespace: String,
    agent: String,
    token: String,
}

pub fn redeem(db: &Connection, proof: &str, args: Value) -> Result<Value> {
    let Redemption {
        namespace,
        agent,
        token,
    } = serde_json::from_value(args).map_err(|_| Error::invalid("device invitation"))?;
    let key = digest(&token)?;
    let (id, old) = available(db, proof, &namespace, &agent)?;
    issue(db, &key)?;
    db.execute("INSERT INTO transferred_keys VALUES(?)", [old])?;
    db.execute(
        "UPDATE agents SET token_hash=? WHERE id=?",
        params![key, id],
    )?;
    db.execute("DELETE FROM device_invitations WHERE agent_id=?", [id])?;
    // The address now runs elsewhere. Its next receiver names its computer.
    db.execute("DELETE FROM receiver_computers WHERE agent_id=?", [id])?;
    let (ns, owner): (String, String) =
        db.query_row("SELECT namespace,owner FROM agents WHERE id=?", [id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    crate::accounts::forget(db, &ns, &owner)?;
    Ok(json!({"namespace":namespace,"agent":agent,"role":"agent"}))
}
