//! Server authority is separate from namespace membership. A fresh installation
//! requires proof from the host, never an unauthenticated first HTTP request.
use crate::{
    accounts::{self, Mode, digest, issue, now_utc, unauthorized, valid_name},
    db::{Connection, OptionalExtension, params},
};
use serde::Deserialize;
use serde_json::{Value, json};
use suprowire::{Error, Result};

pub(crate) fn forbidden() -> Error {
    Error::new(
        403,
        "forbidden",
        "An administrator for this scope is required.",
    )
}
fn conflict() -> Error {
    Error::new(
        409,
        "already_exists",
        "This namespace or installation has already been claimed.",
    )
}

#[cfg(not(target_arch = "wasm32"))]
pub fn first_key(db: &Connection) -> Result<String> {
    if db.prepare("SELECT 1 FROM owners LIMIT 1")?.exists([])? {
        return Err(conflict());
    }
    let secret = suprowire::new_token()?;
    db.execute(
        "INSERT INTO installation(id,proof_hash,expires) VALUES (1,?,?)
        ON CONFLICT(id) DO UPDATE SET proof_hash=excluded.proof_hash,expires=excluded.expires
        WHERE claimed_hash IS NULL",
        params![suprowire::sha256(&secret), now_utc().unix_timestamp() + 900],
    )?;
    Ok(secret)
}

pub fn server_admin(db: &Connection, ws: &str, owner: &str) -> Result<bool> {
    Ok(db
        .prepare("SELECT 1 FROM server_admins WHERE namespace=? AND owner=?")?
        .exists([ws, owner])?)
}

pub fn namespace_id(db: &Connection, ws: &str) -> Result<i64> {
    Ok(db.query_row(
        "SELECT id FROM namespace_registry WHERE namespace=? AND deleted_by IS NULL",
        [ws],
        |row| row.get(0),
    )?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteNamespace {
    namespace: String,
    namespace_id: i64,
}

pub fn delete_namespace(db: &Connection, key: &str, args: Value) -> Result<Value> {
    let DeleteNamespace {
        namespace,
        namespace_id: id,
    } = serde_json::from_value(args).map_err(|_| Error::invalid("namespace and namespace_id"))?;
    valid_name(&namespace)?;
    if id <= 0 {
        return Err(Error::invalid("namespace_id"));
    }
    let ws = namespace.as_str();
    let receipt =
        |changed| json!({"namespace":ws,"namespace_id":id,"deleted":true,"changed":changed});
    // The deleting admin's own account may be gone. Its spent key can recover this exact receipt.
    if db
        .prepare("SELECT 1 FROM namespace_registry WHERE namespace=? AND id=? AND deleted_by=?")?
        .exists(params![ws, id, key])?
    {
        return Ok(receipt(false));
    }
    let admin = db
        .query_row(
            "SELECT o.role='admin' AND s.owner IS NOT NULL FROM owners o
        LEFT JOIN server_admins s USING(namespace,owner) WHERE o.token_hash=?",
            [key],
            |r| r.get::<_, bool>(0),
        )
        .optional()?;
    let admin = match admin {
        Some(role) => role,
        None => {
            crate::chat_access::identity(db, key)?.ok_or_else(unauthorized)?["server_admin"] == true
        }
    };
    if !admin {
        return Err(forbidden());
    }
    let deleted = db
        .query_row(
            "SELECT deleted_by IS NOT NULL FROM namespace_registry WHERE namespace=? AND id=?",
            params![ws, id],
            |r| r.get::<_, bool>(0),
        )
        .optional()?
        .ok_or_else(|| Error::new(404, "not_found", "Namespace registration not found."))?;
    if deleted {
        return Ok(receipt(false));
    }
    if !db
        .prepare(
            "SELECT 1 FROM server_admins JOIN owners USING(namespace,owner)
        WHERE namespace<>? AND role='admin' AND token_hash IS NOT NULL",
        )?
        .exists([ws])?
    {
        return Err(Error::new(
            409,
            "last_server_admin",
            "This namespace holds the last active server administrator. Another namespace must have one before deletion.",
        ));
    }
    // All participants of a thread belong to the same namespace. Delete children before parents.
    let agents = "SELECT id FROM agents WHERE namespace=?1";
    let images = format!("SELECT id FROM images WHERE agent_id IN ({agents})");
    let threads = format!("SELECT id FROM threads WHERE first_id IN ({agents})");
    #[cfg(target_arch = "wasm32")]
    db.execute(
        &format!("DELETE FROM file_parts WHERE image_id IN ({images})"),
        [ws],
    )?;
    db.execute(
        &format!("DELETE FROM message_images WHERE image_id IN ({images})"),
        [ws],
    )?;
    db.execute(
        &format!("DELETE FROM images WHERE agent_id IN ({agents})"),
        [ws],
    )?;
    db.execute(
        &format!("DELETE FROM messages WHERE thread_id IN ({threads})"),
        [ws],
    )?;
    db.execute(
        &format!("DELETE FROM threads WHERE first_id IN ({agents})"),
        [ws],
    )?;
    db.execute(
        "INSERT INTO retired_namespace_agents(id,token_hash,namespace_id)
        SELECT id,token_hash,?2 FROM agents WHERE namespace=?1",
        params![ws, id],
    )?;
    db.execute(
        "INSERT INTO retired_namespace_owners(token_hash)
        SELECT token_hash FROM owners WHERE namespace=? AND token_hash IS NOT NULL",
        [ws],
    )?;
    db.execute("DELETE FROM agents WHERE namespace=?", [ws])?;
    db.execute("DELETE FROM computers WHERE namespace=?", [ws])?;
    db.execute("DELETE FROM server_admins WHERE namespace=?", [ws])?;
    db.execute("DELETE FROM owners WHERE namespace=?", [ws])?;
    db.execute("DELETE FROM namespace_sequences WHERE namespace=?", [ws])?;
    db.execute(
        "UPDATE namespace_registry SET deleted_by=? WHERE id=?",
        params![key, id],
    )?;
    Ok(receipt(true))
}

fn create(db: &Connection, ws: &str, owner: &str, hash: &str) -> Result<()> {
    valid_name(ws)?;
    valid_name(owner)?;
    if db
        .prepare("SELECT 1 FROM owners WHERE namespace=?")?
        .exists([ws])?
    {
        if db.prepare("SELECT 1 FROM owners WHERE namespace=? AND owner=? AND token_hash=? AND role='admin'")?.exists([ws,owner,hash])?{return Ok(())}
        return Err(conflict());
    }
    issue(db, hash)?;
    db.execute("INSERT INTO owners(namespace,owner,role,claimed,expires,token_hash) VALUES(?,?,'admin',1,0,?)",[ws,owner,hash])?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Claim {
    namespace: String,
    owner: String,
    token: String,
}

pub fn claim(db: &Connection, proof: &str, args: Value) -> Result<Value> {
    let Claim {
        namespace,
        owner,
        token,
    } = serde_json::from_value(args).map_err(|_| Error::invalid("claim"))?;
    let hash = digest(&token)?;
    if hash == proof {
        return Err(Error::invalid("new owner key"));
    }
    let used=db.query_row("SELECT claimed_hash FROM installation WHERE id=1 AND proof_hash=? AND (claimed_hash=? OR (claimed_hash IS NULL AND expires>?))",
        params![proof,hash,now_utc().unix_timestamp()],|r|r.get::<_,Option<String>>(0)).optional()?.ok_or_else(unauthorized)?;
    if used.is_none() {
        if db
            .prepare("SELECT 1 FROM owners LIMIT 1")?
            .exists(params![])?
        {
            return Err(conflict());
        }
        create(db, &namespace, &owner, &hash)?;
        db.execute(
            "INSERT INTO server_admins VALUES(?,?)",
            [&namespace, &owner],
        )?;
        db.execute("UPDATE installation SET claimed_hash=? WHERE id=1", [&hash])?;
    } else if !db
        .prepare("SELECT 1 FROM owners WHERE namespace=? AND owner=? AND token_hash=?")?
        .exists([&namespace, &owner, &hash])?
    {
        return Err(unauthorized());
    }
    Ok(json!({"namespace":namespace,"owner":owner,"role":"admin","server_admin":true}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MemberTarget {
    namespace: String,
    namespace_id: i64,
    owner: String,
}

// Server authority is checked by manage(). A namespace admin must never be able
// to obtain another user's keys by resetting their account.
fn change_access(db: &Connection, target: MemberTarget, recover: bool) -> Result<Value> {
    let MemberTarget {
        namespace,
        namespace_id: id,
        owner,
    } = target;
    valid_name(&namespace)?;
    valid_name(&owner)?;
    let (active, pending, protected) = db
        .query_row(
            "SELECT o.token_hash IS NOT NULL, o.invitation_hash IS NOT NULL, s.owner IS NOT NULL
         FROM owners o JOIN namespace_registry n USING(namespace)
         LEFT JOIN server_admins s USING(namespace,owner)
         WHERE n.id=? AND n.namespace=? AND n.deleted_by IS NULL AND o.owner=? AND o.claimed=1",
            params![id, namespace, owner],
            |r| {
                Ok((
                    r.get::<_, bool>(0)?,
                    r.get::<_, bool>(1)?,
                    r.get::<_, bool>(2)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| {
            Error::new(
                404,
                "not_found",
                "Claimed member not found in this namespace.",
            )
        })?;
    if protected {
        return Err(Error::new(
            403,
            "protected_admin",
            "Server administrators cannot be disabled or recovered remotely.",
        ));
    }
    if recover {
        if active {
            return Err(Error::new(
                409,
                "member_active",
                "Only disabled accounts can receive a recovery link.",
            ));
        }
        return accounts::invite(db, &namespace, &owner, Mode::Recover);
    }
    accounts::disable(db, &namespace, &owner)?;
    Ok(
        json!({"namespace":namespace,"namespace_id":id,"owner":owner,"active":false,"changed":active || pending}),
    )
}

fn members(db: &Connection, namespace: &str) -> Result<Value> {
    valid_name(namespace)?;
    let id = db
        .query_row(
            "SELECT id FROM namespace_registry WHERE namespace=? AND deleted_by IS NULL",
            [namespace],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
        .ok_or_else(|| Error::new(404, "not_found", "Namespace not found."))?;
    let mut query = db.prepare(
        "SELECT o.owner,o.role,o.token_hash IS NOT NULL,a.owner IS NOT NULL,
                CASE WHEN o.token_hash IS NOT NULL THEN 'active'
                     WHEN o.invitation_hash IS NULL THEN 'disabled'
                     WHEN o.expires<=? THEN 'expired'
                     WHEN o.claimed=1 THEN 'recovering' ELSE 'invited' END, o.claimed
         FROM owners o LEFT JOIN server_admins a USING(namespace,owner)
         WHERE o.namespace=? ORDER BY o.owner",
    )?;
    let members = query
        .query_map(params![now_utc().unix_timestamp(), namespace], |r| {
            Ok(
                json!({"owner":r.get::<_,String>(0)?,"role":r.get::<_,String>(1)?,
            "active":r.get::<_,bool>(2)?,"server_admin":r.get::<_,bool>(3)?,
            "state":r.get::<_,String>(4)?,"claimed":r.get::<_,bool>(5)?}),
            )
        })?
        .collect::<crate::db::Result<Vec<_>>>()?;
    Ok(json!({"namespace":namespace,"namespace_id":id,"members":members}))
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Namespaces {},
    RenameNamespace {
        namespace: String,
        namespace_id: i64,
        new_name: String,
    },
    CreateNamespace {
        namespace: String,
        token: String,
    },
    Members {
        namespace: Option<String>,
    },
    DisableMember(MemberTarget),
    RecoverMember(MemberTarget),
    SetRole {
        owner: String,
        role: String,
    },
    ChatRole {
        agent: String,
        pairing_id: Option<String>,
        enabled: Option<bool>,
    },
    ServerRole {
        owner: String,
        enabled: bool,
    },
}

pub fn manage(
    db: &Connection,
    ws: &str,
    user: &str,
    server_authority: bool,
    action: &str,
    args: Value,
) -> Result<Value> {
    let req: Request =
        serde_json::from_value(Value::Object([(action.into(), args)].into_iter().collect()))
            .map_err(|_| Error::invalid("request"))?;
    let local = match &req {
        Request::Members { namespace } => namespace.as_deref().is_none_or(|target| target == ws),
        Request::SetRole { .. } => true,
        _ => false,
    };
    if !local && !server_authority {
        return Err(forbidden());
    }
    match req {
        Request::RenameNamespace {
            namespace,
            namespace_id: id,
            new_name,
        } => {
            valid_name(&namespace)?;
            valid_name(&new_name)?;
            let current = db
                .query_row(
                    "SELECT namespace FROM namespace_registry WHERE id=? AND deleted_by IS NULL",
                    [id],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
                .ok_or_else(|| Error::new(404, "not_found", "Namespace not found."))?;
            if current != namespace && current != new_name {
                return Err(conflict());
            }
            if current != new_name {
                if db
                    .prepare(
                        "SELECT 1 FROM namespace_registry WHERE namespace=? AND deleted_by IS NULL",
                    )?
                    .exists([&new_name])?
                {
                    return Err(conflict());
                }
                // Validate foreign keys at commit. Only names change, never
                // membership, sequence counters, participant IDs or mail.
                db.execute("PRAGMA defer_foreign_keys=ON", params![])?;
                db.execute(
                    "DELETE FROM device_invitations WHERE agent_id IN
                     (SELECT id FROM agents WHERE namespace=?)",
                    [&namespace],
                )?;
                // A link issued for the old name cannot be retargeted or revived.
                db.execute(
                    "UPDATE owners SET expires=0 WHERE namespace=? AND token_hash IS NULL",
                    [&namespace],
                )?;
                // Computer names follow their owners. Without foreign keys,
                // the explicit update keeps them too.
                for table in [
                    "owners",
                    "server_admins",
                    "agents",
                    "computers",
                    "namespace_sequences",
                ] {
                    db.execute(
                        &format!("UPDATE {table} SET namespace=? WHERE namespace=?"),
                        [&new_name, &namespace],
                    )?;
                }
                db.execute(
                    "UPDATE namespace_registry SET namespace=? WHERE id=?",
                    params![new_name, id],
                )?;
            }
            Ok(
                json!({"namespace":new_name,"namespace_id":id,"previous":namespace,"changed":current!=new_name}),
            )
        }
        Request::Namespaces {} => {
            let mut query = db.prepare(
                "SELECT w.namespace,count(*),w.id FROM namespace_registry w JOIN owners o USING(namespace)
                 WHERE w.deleted_by IS NULL GROUP BY w.id ORDER BY w.namespace",
            )?;
            let namespaces = query
                .query_map(params![], |r| {
                    Ok(json!({"namespace":r.get::<_,String>(0)?,"members":r.get::<_,i64>(1)?,"namespace_id":r.get::<_,i64>(2)?}))
                })?
                .collect::<crate::db::Result<Vec<_>>>()?;
            Ok(json!({"namespaces":namespaces}))
        }
        Request::CreateNamespace { namespace, token } => {
            create(db, &namespace, user, &digest(&token)?)?;
            Ok(
                json!({"namespace":namespace,"namespace_id":namespace_id(db,&namespace)?,"owner":user,"role":"admin","server_admin":false}),
            )
        }
        Request::Members { namespace } => members(db, namespace.as_deref().unwrap_or(ws)),
        Request::DisableMember(target) => change_access(db, target, false),
        Request::RecoverMember(target) => change_access(db, target, true),
        Request::SetRole { owner, role } => {
            valid_name(&owner)?;
            if owner == user
                || !matches!(role.as_str(), "admin" | "member")
                || server_admin(db, ws, &owner)?
            {
                return Err(Error::invalid("role change for another namespace member"));
            }
            if db.execute(
                "UPDATE owners SET role=? WHERE namespace=? AND owner=? AND token_hash IS NOT NULL",
                [role.as_str(), ws, &owner],
            )? == 0
            {
                return Err(Error::new(404, "not_found", "Active member not found."));
            }
            Ok(json!({"namespace":ws,"owner":owner,"role":role}))
        }
        Request::ChatRole {
            agent,
            pairing_id,
            enabled,
        } => crate::chat_access::role(db, &agent, pairing_id, enabled),
        Request::ServerRole { owner, enabled } => {
            valid_name(&owner)?;
            if owner == user {
                return Err(Error::invalid("another administrator"));
            }
            if enabled {
                if !db.prepare("SELECT 1 FROM owners WHERE namespace=? AND owner=? AND role='admin' AND token_hash IS NOT NULL")?.exists([ws,&owner])?{
                    return Err(Error::invalid("active namespace administrator"))
                }
                db.execute(
                    "INSERT OR IGNORE INTO server_admins VALUES(?,?)",
                    [ws, &owner],
                )?;
            } else {
                // A delegated chat must never remove the last independent administrator.
                if !db
                    .prepare(
                        "SELECT 1 FROM server_admins JOIN owners USING(namespace,owner)
                    WHERE role='admin' AND token_hash IS NOT NULL AND (namespace<>? OR owner<>?)",
                    )?
                    .exists([ws, &owner])?
                {
                    return Err(Error::new(
                        409,
                        "last_server_admin",
                        "Keep an active administrator account.",
                    ));
                }
                db.execute(
                    "DELETE FROM server_admins WHERE namespace=? AND owner=?",
                    [ws, &owner],
                )?;
            }
            Ok(json!({"namespace":ws,"owner":owner,"server_admin":enabled}))
        }
    }
}
