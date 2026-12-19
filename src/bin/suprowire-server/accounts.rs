use crate::db::{self, Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use suprowire::{Error, Result, name, new_token, sha256, token};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[derive(Debug)]
pub struct Agent {
    pub id: i64,
    pub namespace: String,
    pub owner: String,
    pub address: String,
    pub visibility: String,
    pub creation_type: String,
}

pub fn now_utc() -> OffsetDateTime {
    #[cfg(not(target_arch = "wasm32"))]
    {
        OffsetDateTime::now_utc()
    }
    #[cfg(target_arch = "wasm32")]
    {
        OffsetDateTime::from_unix_timestamp_nanos(js_sys::Date::now() as i128 * 1_000_000).unwrap()
    }
}

pub fn timestamp(t: OffsetDateTime) -> String {
    t.format(&Rfc3339)
        .expect("UTC timestamp")
        .replace('Z', "+00:00")
}

pub fn valid_name(s: &str) -> Result<()> {
    if name(s) {
        Ok(())
    } else {
        Err(Error::new(
            400,
            "invalid_name",
            "Expected a name matching [a-z][a-z0-9_-]{0,31}.",
        ))
    }
}

pub(crate) fn digest(raw: &str) -> Result<String> {
    if !token(raw) {
        return Err(Error::new(
            400,
            "invalid_key",
            "Expected a 32-byte URL-safe key.",
        ));
    }
    Ok(sha256(raw))
}

fn reused() -> Error {
    Error::new(409, "key_reused", "Use a fresh key for this operation.")
}

// Keep retired digests as tombstones, even across addresses and namespaces.
pub(crate) fn issue(db: &Connection, key: &str) -> Result<()> {
    if db.execute("INSERT OR IGNORE INTO issued_keys VALUES (?)", [key])? == 0 {
        return Err(reused());
    }
    Ok(())
}

pub fn disable(db: &Connection, namespace: &str, owner: &str) -> Result<()> {
    valid_name(namespace)?;
    valid_name(owner)?;
    if db.execute(
        "UPDATE owners SET token_hash=NULL,invitation_hash=NULL,expires=0
                   WHERE namespace=? AND owner=?",
        [namespace, owner],
    )? == 0
    {
        return Err(Error::new(404, "not_found", "Owner not found."));
    }
    db.execute(
        "DELETE FROM device_invitations WHERE agent_id IN
         (SELECT id FROM agents WHERE namespace=? AND owner=?)",
        [namespace, owner],
    )?;
    db.execute(
        "UPDATE agents SET token_hash=NULL,active=0 WHERE namespace=? AND owner=? AND deleted=0",
        [namespace, owner],
    )?;
    Ok(())
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub enum Mode {
    Bootstrap,
    Recover,
    Invite,
}

pub fn invite(db: &Connection, namespace: &str, owner: &str, mode: Mode) -> Result<Value> {
    valid_name(namespace)?;
    valid_name(owner)?;
    let now = now_utc().replace_nanosecond(0).unwrap();
    let role = match mode {
        Mode::Bootstrap => {
            if db
                .prepare("SELECT 1 FROM owners WHERE namespace=?")?
                .exists([namespace])?
            {
                return Err(Error::new(
                    409,
                    "already_exists",
                    "This namespace already exists.",
                ));
            }
            "admin"
        }
        Mode::Recover => {
            disable(db, namespace, owner)?;
            // The upsert preserves the original role and claimed flag.
            "member"
        }
        Mode::Invite => {
            if db
                .prepare(
                    "SELECT 1 FROM owners WHERE namespace=? AND owner=?
                AND (claimed OR invitation_hash IS NULL OR role!='member')",
                )?
                .exists(params![namespace, owner])?
            {
                return Err(Error::new(
                    409,
                    "already_exists",
                    "This name is already assigned.",
                ));
            }
            "member"
        }
    };
    let raw = new_token()?;
    let expires = now + time::Duration::minutes(10);
    let proof = sha256(&raw);
    issue(db, &proof)?;
    db.execute(
        "INSERT INTO owners(namespace,owner,role,invitation_hash,expires)
                VALUES (?,?,?,?,?) ON CONFLICT(namespace,owner) DO UPDATE SET
                invitation_hash=excluded.invitation_hash,expires=excluded.expires",
        params![namespace, owner, role, proof, expires.unix_timestamp()],
    )?;
    let mut result = json!({"namespace":namespace,"owner":owner,"invitation":raw,"expires_at":timestamp(expires)});
    // An operator may also need to replace an expired, never-claimed bootstrap link.
    if matches!(mode, Mode::Recover)
        && db
            .prepare("SELECT 1 FROM owners WHERE namespace=? AND owner=? AND claimed=1")?
            .exists([namespace, owner])?
    {
        result["recovery"] = json!(true);
    }
    Ok(result)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Enrollment {
    namespace: String,
    owner: String,
    token: String,
}

pub fn enroll(db: &Connection, proof: &str, args: Value, recovery: bool) -> Result<Value> {
    let Enrollment {
        namespace,
        owner,
        token,
    } = serde_json::from_value(args).map_err(|_| Error::invalid("request"))?;
    valid_name(&namespace)?;
    valid_name(&owner)?;
    let key = digest(&token)?;
    let identity = db
        .query_row(
            "SELECT namespace,owner,role FROM owners WHERE namespace=? AND owner=?
         AND invitation_hash=? AND token_hash IS NULL AND expires>? AND claimed=?
         AND EXISTS (SELECT 1 FROM issued_keys WHERE digest=invitation_hash)",
            params![
                namespace,
                owner,
                proof,
                now_utc().unix_timestamp(),
                recovery
            ],
            owner_info,
        )
        .optional()?
        .ok_or_else(|| {
            Error::new(
                403,
                "invalid_invitation",
                "Invitation unavailable or expired.",
            )
        })?;
    // The entire exchange runs in one transaction. Only the new local key
    // can confirm success after a lost response.
    issue(db, &key)?;
    db.execute(
        "UPDATE owners SET token_hash=?,claimed=1,invitation_hash=NULL,expires=0 WHERE invitation_hash=?",
        [&key, proof],
    )?;
    Ok(identity)
}

fn owner_info(row: &db::Row<'_>) -> db::Result<Value> {
    let namespace: String = row.get(0)?;
    let owner: String = row.get(1)?;
    let role: String = row.get(2)?;
    Ok(json!({"namespace":namespace,"owner":owner,"role":role}))
}

pub fn unauthorized() -> Error {
    Error::new(
        401,
        "unauthorized",
        "Valid credentials for this operation are required.",
    )
}

fn find_agent(db: &Connection, key: &str) -> Result<Option<Agent>> {
    let result = db
        .prepare_cached(
            "SELECT id,namespace,owner,address,visibility,deleted,creation_type
               FROM agent_directory WHERE token_hash=? AND (active=1 OR deleted=1)",
        )?
        .query_row([key], |r| {
            Ok((
                Agent {
                    id: r.get(0)?,
                    namespace: r.get(1)?,
                    owner: r.get(2)?,
                    address: r.get(3)?,
                    visibility: r.get(4)?,
                    creation_type: r.get(6)?,
                },
                r.get::<_, bool>(5)?,
            ))
        })
        .optional()?;
    let retired = match &result {
        Some((_, deleted)) => *deleted,
        None => db
            .prepare("SELECT 1 FROM retired_namespace_agents WHERE token_hash=?")?
            .exists([key])?,
    };
    if retired {
        return Err(Error::new(
            410,
            "agent_deleted",
            "This receiving address was deleted.",
        ));
    }
    if result.is_none()
        && db
            .prepare("SELECT 1 FROM transferred_keys WHERE token_hash=?")?
            .exists([key])?
    {
        return Err(Error::new(
            410,
            "agent_transferred",
            "This address was paired on another device.",
        ));
    }
    Ok(result.map(|(agent, _)| agent))
}

pub fn observe(
    db: &Connection,
    key: &str,
    client: &str,
    pairing: Option<&str>,
    computer: Option<&str>,
) -> Result<()> {
    let kind = match client {
        "codex" | "claude" => client,
        _ => "unknown",
    };
    db.execute(
        "INSERT INTO receiver_clients(agent_id,credential,client)
         SELECT id,token_hash,?2 FROM agents WHERE token_hash=?1 AND active=1 AND deleted=0
         ON CONFLICT(agent_id) DO UPDATE SET credential=excluded.credential,client=excluded.client
         WHERE credential<>excluded.credential OR client<>excluded.client",
        [key, kind],
    )?;
    // A changed report means the computer was renamed there. Cloud renames
    // last until then. A receiver without a valid report names no computer,
    // so an address moved elsewhere never keeps the previous computer's name.
    let agent = db
        .query_row(
            "SELECT id,namespace,owner FROM agents WHERE token_hash=? AND active=1 AND deleted=0",
            [key],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            },
        )
        .optional()?;
    if let Some((agent, ns, owner)) = agent {
        match computer.and_then(suprowire::computer::parse) {
            Some((id, name)) if room(db, Some(agent), &ns, &owner, &id)? => {
                db.execute(
                    "INSERT INTO computers(namespace,owner,id,name,reported) VALUES(?1,?2,?3,?4,?4)
                     ON CONFLICT DO UPDATE SET name=excluded.name, reported=excluded.reported
                     WHERE reported IS NOT excluded.reported",
                    params![ns, owner, id, name],
                )?;
                db.execute(
                    "INSERT INTO receiver_computers(agent_id,computer) VALUES(?1,?2)
                     ON CONFLICT(agent_id) DO UPDATE SET computer=excluded.computer
                     WHERE computer<>excluded.computer",
                    params![agent, id],
                )?;
            }
            _ => {
                db.execute("DELETE FROM receiver_computers WHERE agent_id=?", [agent])?;
            }
        }
    }
    crate::chat_access::observe(db, key, pairing.filter(|_| kind != "unknown"))
}

/// Whether the owner can name this computer in the workspace. At the limit,
/// forget the computers that no address of the owner runs on any more. The
/// address reporting this computer no longer runs on its previous one.
fn room(db: &Connection, agent: Option<i64>, ns: &str, owner: &str, id: &str) -> Result<bool> {
    let count = || -> Result<i64> {
        Ok(db.query_row(
            "SELECT count(*) FROM computers WHERE namespace=? AND owner=?",
            [ns, owner],
            |r| r.get(0),
        )?)
    };
    if db
        .prepare_cached("SELECT 1 FROM computers WHERE namespace=? AND owner=? AND id=?")?
        .exists([ns, owner, id])?
        || count()? < MAX_COMPUTERS
    {
        return Ok(true);
    }
    db.execute(
        "DELETE FROM computers WHERE namespace=?1 AND owner=?2 AND id NOT IN
         (SELECT rc.computer FROM receiver_computers rc JOIN agents a ON a.id=rc.agent_id
          WHERE a.namespace=?1 AND a.owner=?2 AND a.deleted=0 AND a.id IS NOT ?3)",
        params![ns, owner, agent],
    )?;
    Ok(count()? < MAX_COMPUTERS)
}

pub fn authenticate(db: &Connection, key: &str) -> Result<Agent> {
    find_agent(db, key)?.ok_or_else(unauthorized)
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Manage {
    Me {},
    Agents {},
    Invite {
        owner: String,
    },
    InviteDevice {
        agent: String,
    },
    Register {
        name: String,
        token: String,
        creation_type: String,
        #[serde(default = "private")]
        visibility: String,
    },
    Rotate {
        name: String,
        token: String,
        disabled_id: Option<i64>,
        previous_credential: Option<String>,
    },
    Revoke {
        name: String,
    },
    RenameAgent {
        agent: String,
        agent_id: i64,
        new_name: String,
    },
    DeleteAgent {
        name: String,
        agent_id: i64,
    },
    Visibility {
        name: String,
        visibility: String,
    },
    RenameComputer {
        id: String,
        name: String,
    },
}

/// Computers with a name per owner and workspace.
const MAX_COMPUTERS: i64 = 100;

fn private() -> String {
    "private".into()
}

fn check_visibility(v: &str) -> Result<()> {
    if matches!(v, "private" | "namespace") {
        Ok(())
    } else {
        Err(Error::new(
            400,
            "invalid_visibility",
            "Choose private or namespace.",
        ))
    }
}

pub(crate) fn insert_agent(
    db: &Connection,
    ws: &str,
    user: &str,
    agent: &str,
    visibility: &str,
    key: &str,
    creation_type: &str,
) -> Result<()> {
    // A retry of delete_agent must never be able to target a reused participant ID.
    db.execute("INSERT INTO agents(id,namespace,owner,name,visibility,active,token_hash,creation_type)
        VALUES(max(coalesce((SELECT max(id) FROM agents),0),coalesce((SELECT max(id) FROM retired_namespace_agents),0))+1,?,?,?,?,1,?,?)",
        params![ws,user,agent,visibility,key,creation_type])?;
    Ok(())
}

pub fn manage(db: &Connection, key: &str, action: &str, args: Value) -> Result<Value> {
    if action == "me"
        && args.as_object().is_some_and(|o| o.is_empty())
        && let Some(a) = find_agent(db, key)?
    {
        return Ok(
            json!({"namespace":a.namespace,"namespace_id":crate::administration::namespace_id(db,&a.namespace)?,
                "owner":a.owner,"role":"agent","agent":a.address,"creation_type":a.creation_type}),
        );
    }
    let identity = db
        .query_row(
            "SELECT namespace,owner,role FROM owners WHERE token_hash=?",
            [key],
            owner_info,
        )
        .optional()?;
    // A chat key only selects administrative operations. It never becomes
    // an owner profile, even if the owner already administers this server.
    let identity = match identity {
        Some(owner) => Some(owner),
        None => crate::chat_access::identity(db, key)?,
    };
    let Some(identity) = identity else {
        if db
            .prepare("SELECT 1 FROM retired_namespace_owners WHERE token_hash=?")?
            .exists([key])?
        {
            return Err(Error::new(
                410,
                "namespace_deleted",
                "This namespace was deleted.",
            ));
        }
        return Err(unauthorized());
    };
    let ws = identity["namespace"].as_str().unwrap();
    let user = identity["owner"].as_str().unwrap();
    let chat = identity["role"] == "chat";
    if chat {
        if action == "me" && args.as_object().is_some_and(|o| o.is_empty()) {
            return Ok(identity);
        }
        if identity["server_admin"] != true {
            return Err(unauthorized());
        }
    }
    if matches!(
        action,
        "namespaces"
            | "rename_namespace"
            | "create_namespace"
            | "members"
            | "disable_member"
            | "recover_member"
            | "set_role"
            | "server_role"
            | "chat_role"
    ) {
        if !chat && identity["role"] != "admin" {
            return Err(crate::administration::forbidden());
        }
        return crate::administration::manage(
            db,
            ws,
            user,
            chat || crate::administration::server_admin(db, ws, user)?,
            action,
            args,
        );
    }
    if chat && action != "invite" {
        return Err(unauthorized());
    }
    if !matches!(
        action,
        "me" | "agents"
            | "invite"
            | "invite_device"
            | "register"
            | "rotate"
            | "revoke"
            | "rename_agent"
            | "delete_agent"
            | "visibility"
            | "rename_computer"
    ) {
        return Err(Error::new(404, "not_found", "Operation not found."));
    }
    // A caller asking to preserve keys must never fall back to a normal rotation.
    if action == "rotate" && args.get("previous_credential").is_some_and(Value::is_null) {
        return Err(Error::invalid("previous_credential"));
    }
    let command: Manage =
        serde_json::from_value(Value::Object([(action.into(), args)].into_iter().collect()))
            .map_err(|_| Error::invalid("request"))?;
    let agent = match &command {
        Manage::Me {} => {
            let root = crate::administration::server_admin(db, ws, user)?;
            let id = crate::administration::namespace_id(db, ws)?;
            let mut result = identity;
            result["server_admin"] = json!(root);
            result["namespace_id"] = json!(id);
            return Ok(result);
        }
        Manage::Agents {} => {
            let mut query = db.prepare(
                "SELECT address, visibility, active, a.id, r.client, a.creation_type, c.id, c.name
                 FROM agent_directory a
                 LEFT JOIN receiver_clients r ON r.agent_id=a.id AND r.credential=a.token_hash
                 LEFT JOIN receiver_computers rc ON rc.agent_id=a.id
                 LEFT JOIN computers c ON c.namespace=a.namespace AND c.owner=a.owner AND c.id=rc.computer
                 WHERE a.namespace=? AND a.owner=? AND deleted=0 ORDER BY a.name",
            )?;
            let agents = query
                .query_map([ws, user], |r| {
                    let address: String = r.get(0)?;
                    let visibility: String = r.get(1)?;
                    let active: bool = r.get(2)?;
                    let client:Option<String> = r.get(4)?;
                    let state = if !active { "disabled" } else if client.is_some() { "offline" } else { "registered" };
                    let mut agent = json!({"agent":address,"visibility":visibility,"active":active,"agent_id":r.get::<_,i64>(3)?,
                        "client":client,"state":state,"creation_type":r.get::<_,String>(5)?});
                    if let Some(id) = r.get::<_, Option<String>>(6)? {
                        agent["computer"] = json!({"id":id,"name":r.get::<_,String>(7)?});
                    }
                    Ok(agent)
                })?
                .collect::<db::Result<Vec<_>>>()?;
            return Ok(json!({"namespace":ws,"agents":agents}));
        }
        Manage::RenameComputer { id, name } => {
            if !suprowire::computer::id(id) {
                return Err(Error::invalid("id"));
            }
            let name = suprowire::computer::name(name).ok_or_else(|| Error::invalid("name"))?;
            if !room(db, None, ws, user, id)? {
                return Err(Error::new(
                    409,
                    "too_many_computers",
                    "Chats on 100 of your computers already use this workspace. Remove an address on one of them first.",
                ));
            }
            // The computer itself renames here, so its next report matches.
            let changed = db.execute(
                "INSERT INTO computers(namespace,owner,id,name,reported) VALUES(?1,?2,?3,?4,?4)
                 ON CONFLICT DO UPDATE SET name=excluded.name, reported=excluded.reported
                 WHERE name<>excluded.name OR reported IS NOT excluded.reported",
                params![ws, user, id, name],
            )? > 0;
            return Ok(json!({"computer":{"id":id,"name":name},"changed":changed}));
        }
        Manage::InviteDevice { agent } => return crate::devices::invite(db, ws, user, agent),
        Manage::Invite { owner } => {
            if !chat && identity["role"] != "admin" {
                return Err(Error::new(
                    403,
                    "forbidden",
                    "Namespace administrator required.",
                ));
            }
            return invite(db, ws, owner, Mode::Invite);
        }
        Manage::RenameAgent {
            agent,
            agent_id,
            new_name,
        } => {
            valid_name(new_name)?;
            let old = suprowire::Address::parse(agent)
                .filter(|a| a.owner == user && a.namespace == ws)
                .ok_or_else(|| Error::invalid("address"))?;
            let current = db
                .query_row(
                    "SELECT name FROM agents WHERE namespace=? AND owner=? AND id=? AND deleted=0",
                    params![ws, user, agent_id],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
                .ok_or_else(|| Error::new(404, "not_found", "Address not found."))?;
            if current != *new_name {
                if current != old.agent || db.prepare("SELECT 1 FROM agents WHERE namespace=? AND owner=? AND name=? AND deleted=0")?.exists([ws,user,new_name])? {
                    return Err(Error::new(409,"already_exists","The address changed or is already taken."));
                }
                db.execute(
                    "DELETE FROM device_invitations WHERE agent_id=?",
                    [*agent_id],
                )?;
                db.execute(
                    "UPDATE agents SET name=? WHERE id=?",
                    params![new_name, agent_id],
                )?;
            }
            let address = suprowire::Address {
                agent: new_name,
                ..old
            }
            .to_string();
            return Ok(
                json!({"namespace":ws,"agent":address,"agent_id":agent_id,"previous":agent,"changed":current!=*new_name}),
            );
        }
        Manage::DeleteAgent { name, agent_id } => {
            valid_name(name)?;
            let deleted: bool = db
                .query_row(
                    "SELECT deleted FROM agents WHERE id=? AND namespace=? AND owner=? AND name=?",
                    params![agent_id, ws, user, name],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or_else(|| Error::new(404, "not_found", "No such agent under this account."))?;
            if !deleted {
                // remove_retired_drafts also covers returns retired by a trigger.
                // Keep the retired digest so its receiver can distinguish deletion from revocation.
                db.execute(
                    "UPDATE agents SET active=0,deleted=1 WHERE id=?",
                    [*agent_id],
                )?;
            }
            return Ok(
                json!({"namespace":ws,"agent":suprowire::Address {owner:user, namespace:ws, agent:name}.to_string(),"agent_id":agent_id,"deleted":true,"changed":!deleted}),
            );
        }
        Manage::Register { name, .. }
        | Manage::Rotate { name, .. }
        | Manage::Revoke { name }
        | Manage::Visibility { name, .. } => name,
    };
    valid_name(agent)?;
    let address = suprowire::Address {
        owner: user,
        namespace: ws,
        agent,
    }
    .to_string();
    let row = db
        .query_row(
            "SELECT id,visibility,token_hash,active,creation_type FROM agents WHERE namespace=? AND owner=? AND name=? AND deleted=0",
            [ws, user, agent],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, bool>(3)?,
                    r.get::<_, String>(4)?,
                ))
            },
        )
        .optional()?;
    let (visibility, creation_type) = if let Manage::Register {
        token,
        visibility,
        creation_type,
        ..
    } = &command
    {
        check_visibility(visibility)?;
        // 3.0 has no automatic addresses. Only the 2.4 conversion retires old ones.
        if !matches!(creation_type.as_str(), "manual" | "generated") {
            return Err(Error::invalid("creation_type"));
        }
        let key = digest(token)?;
        if let Some((_, old, prior, active, original)) = row {
            if !active
                || prior.as_ref() != Some(&key)
                || &old != visibility
                || &original != creation_type
            {
                return Err(Error::new(
                    409,
                    "already_exists",
                    "Agent already exists. Rotate its key instead.",
                ));
            }
        } else {
            issue(db, &key)?;
            insert_agent(db, ws, user, agent, visibility, &key, creation_type)?;
        }
        (visibility.clone(), creation_type.clone())
    } else {
        let (id, old, prior, active, original) =
            row.ok_or_else(|| Error::new(404, "not_found", "No such agent under this account."))?;
        let visibility = match command {
            Manage::Rotate {
                token,
                disabled_id,
                previous_credential,
                ..
            } => {
                let key = digest(&token)?;
                if let Some(previous) = &previous_credential {
                    if disabled_id.is_some()
                        || previous == &key
                        || previous.len() != 64
                        || !previous
                            .bytes()
                            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
                    {
                        return Err(Error::invalid("previous_credential"));
                    }
                    // A retry can only confirm the same active mailbox with the
                    // exact new token previously saved in the pending profile.
                    if !active || (prior.as_ref() != Some(previous) && prior.as_ref() != Some(&key))
                    {
                        return Err(Error::new(
                            409,
                            "address_changed",
                            "Expected the same active agent credential.",
                        ));
                    }
                }
                // A guided reconnect must never rotate a different or already live mailbox.
                // Allow the same local key to complete an interrupted request.
                if let Some(expected) = disabled_id
                    && (expected != id || (active && prior.as_ref() != Some(&key)))
                {
                    return Err(Error::new(
                        409,
                        "address_changed",
                        "Expected the same disabled address.",
                    ));
                }
                if !active || prior.as_ref() != Some(&key) {
                    issue(db, &key)?;
                    if let Some(previous) = previous_credential
                        && db.execute(
                            "UPDATE agent_public_keys SET credential=? WHERE agent_id=? AND credential=?",
                            params![key, id, previous],
                        )? != 1
                    {
                        return Err(Error::new(
                            409,
                            "key_changed",
                            "Expected the active agent's encryption key.",
                        ));
                    }
                    db.execute(
                        "UPDATE agents SET token_hash=?,active=1 WHERE id=?",
                        params![key, id],
                    )?;
                }
                old
            }
            Manage::Revoke { .. } => {
                db.execute("UPDATE agents SET active=0 WHERE id=?", [id])?;
                return Ok(
                    json!({"namespace":ws,"agent":address,"active":false,"creation_type":original}),
                );
            }
            Manage::Visibility { visibility, .. } => {
                check_visibility(&visibility)?;
                db.execute(
                    "UPDATE agents SET visibility=? WHERE id=?",
                    params![visibility, id],
                )?;
                visibility
            }
            _ => unreachable!(),
        };
        (visibility, original)
    };
    Ok(
        json!({"namespace":ws,"agent":address,"visibility":visibility,"creation_type":creation_type}),
    )
}
