use crate::db::{self, Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use suprowire::{Error, Result, name, new_token, sha256, token};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[derive(Debug)]
pub struct Agent {
    pub id: i64,
    pub workspace: String,
    pub owner: String,
    pub address: String,
    pub visibility: String,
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

// Keep retired digests as tombstones, even across addresses and workspaces.
pub(crate) fn issue(db: &Connection, key: &str) -> Result<()> {
    if db.execute("INSERT OR IGNORE INTO issued_keys VALUES (?)", [key])? == 0 {
        return Err(reused());
    }
    Ok(())
}

pub fn disable(db: &Connection, workspace: &str, owner: &str) -> Result<()> {
    valid_name(workspace)?;
    valid_name(owner)?;
    if db.execute(
        "UPDATE owners SET token_hash=NULL,invitation_hash=NULL,expires=0
                   WHERE workspace=? AND owner=?",
        [workspace, owner],
    )? == 0
    {
        return Err(Error::new(404, "not_found", "Owner not found."));
    }
    db.execute(
        "UPDATE agents SET token_hash=NULL,active=0 WHERE workspace=? AND owner=? AND deleted=0",
        [workspace, owner],
    )?;
    Ok(())
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub enum Mode {
    Bootstrap,
    Recover,
    Invite,
}

pub fn invite(db: &Connection, workspace: &str, owner: &str, mode: Mode) -> Result<Value> {
    valid_name(workspace)?;
    valid_name(owner)?;
    let now = now_utc().replace_nanosecond(0).unwrap();
    let role = match mode {
        Mode::Bootstrap => {
            if db
                .prepare("SELECT 1 FROM owners WHERE workspace=?")?
                .exists([workspace])?
            {
                return Err(Error::new(
                    409,
                    "already_exists",
                    "This workspace already exists.",
                ));
            }
            "admin"
        }
        Mode::Recover => {
            disable(db, workspace, owner)?;
            // The upsert preserves the original role and claimed flag.
            "member"
        }
        Mode::Invite => {
            if db
                .prepare(
                    "SELECT 1 FROM owners WHERE workspace=? AND owner=?
                AND (claimed OR invitation_hash IS NULL OR expires>? OR role!='member')",
                )?
                .exists(params![workspace, owner, now.unix_timestamp()])?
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
    let expires = now + time::Duration::days(1);
    db.execute(
        "INSERT INTO owners(workspace,owner,role,invitation_hash,expires)
                VALUES (?,?,?,?,?) ON CONFLICT(workspace,owner) DO UPDATE SET
                invitation_hash=excluded.invitation_hash,expires=excluded.expires",
        params![
            workspace,
            owner,
            role,
            sha256(&raw),
            expires.unix_timestamp()
        ],
    )?;
    Ok(
        json!({"workspace":workspace,"owner":owner,"invitation":raw,"expires_at":timestamp(expires)}),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Enrollment {
    invitation: String,
    token: String,
}

pub fn enroll(db: &Connection, args: Value) -> Result<Value> {
    let args: Enrollment = serde_json::from_value(args).map_err(|_| Error::invalid("request"))?;
    let invitation = digest(&args.invitation)?;
    let key = digest(&args.token)?;
    let (identity, claimed) = db
        .query_row(
            "SELECT workspace,owner,role,token_hash IS NOT NULL FROM owners WHERE invitation_hash=?
         AND (token_hash=? OR (token_hash IS NULL AND expires>?))",
            params![invitation, key, now_utc().unix_timestamp()],
            |r| Ok((owner_info(r)?, r.get::<_, bool>(3)?)),
        )
        .optional()?
        .ok_or_else(|| {
            Error::new(
                403,
                "invalid_invitation",
                "Invitation unavailable or expired.",
            )
        })?;
    if key == invitation {
        return Err(reused());
    }
    if !claimed {
        issue(db, &key)?;
        db.execute(
            "UPDATE owners SET token_hash=?,claimed=1 WHERE invitation_hash=?",
            [&key, &invitation],
        )?;
    }
    Ok(identity)
}

fn owner_info(row: &db::Row<'_>) -> db::Result<Value> {
    let workspace: String = row.get(0)?;
    let owner: String = row.get(1)?;
    let role: String = row.get(2)?;
    Ok(json!({"workspace":workspace,"owner":owner,"role":role}))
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
            "SELECT id,workspace,owner,owner || '/' || name,visibility,deleted
               FROM agents WHERE token_hash=? AND (active=1 OR deleted=1)",
        )?
        .query_row([key], |r| {
            Ok((
                Agent {
                    id: r.get(0)?,
                    workspace: r.get(1)?,
                    owner: r.get(2)?,
                    address: r.get(3)?,
                    visibility: r.get(4)?,
                },
                r.get::<_, bool>(5)?,
            ))
        })
        .optional()?;
    let retired = match &result {
        Some((_, deleted)) => *deleted,
        None => db
            .prepare("SELECT 1 FROM retired_workspace_agents WHERE token_hash=?")?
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
        #[serde(default = "private")]
        visibility: String,
    },
    Rotate {
        name: String,
        token: String,
    },
    Revoke {
        name: String,
    },
    DeleteAgent {
        name: String,
        agent_id: i64,
    },
    Visibility {
        name: String,
        visibility: String,
    },
}

fn private() -> String {
    "private".into()
}

fn check_visibility(v: &str) -> Result<()> {
    if matches!(v, "private" | "workspace") {
        Ok(())
    } else {
        Err(Error::new(
            400,
            "invalid_visibility",
            "Choose private or workspace.",
        ))
    }
}

pub fn manage(db: &Connection, key: &str, action: &str, args: Value) -> Result<Value> {
    if action == "me"
        && args.as_object().is_some_and(|o| o.is_empty())
        && let Some(a) = find_agent(db, key)?
    {
        return Ok(
            json!({"workspace":a.workspace,"workspace_id":crate::administration::workspace_id(db,&a.workspace)?,"owner":a.owner,"role":"agent","agent":a.address}),
        );
    }
    let identity = db
        .query_row(
            "SELECT workspace,owner,role FROM owners WHERE token_hash=?",
            [key],
            owner_info,
        )
        .optional()?;
    let Some(identity) = identity else {
        if db
            .prepare("SELECT 1 FROM retired_workspace_owners WHERE token_hash=?")?
            .exists([key])?
        {
            return Err(Error::new(
                410,
                "workspace_deleted",
                "This workspace was deleted.",
            ));
        }
        return Err(unauthorized());
    };
    let ws = identity["workspace"].as_str().unwrap();
    let user = identity["owner"].as_str().unwrap();
    if matches!(
        action,
        "workspaces" | "create_workspace" | "members" | "set_role" | "server_role"
    ) {
        return crate::administration::manage(
            db,
            ws,
            user,
            identity["role"] == "admin",
            action,
            args,
        );
    }
    if !matches!(
        action,
        "me" | "agents"
            | "invite"
            | "invite_device"
            | "register"
            | "rotate"
            | "revoke"
            | "delete_agent"
            | "visibility"
    ) {
        return Err(Error::new(404, "not_found", "Operation not found."));
    }
    let command: Manage =
        serde_json::from_value(Value::Object([(action.into(), args)].into_iter().collect()))
            .map_err(|_| Error::invalid("request"))?;
    let agent = match &command {
        Manage::Me {} => {
            let root = crate::administration::server_admin(db, ws, user)?;
            let id = crate::administration::workspace_id(db, ws)?;
            let mut result = identity;
            result["server_admin"] = json!(root);
            result["workspace_id"] = json!(id);
            return Ok(result);
        }
        Manage::Agents {} => {
            let mut query = db.prepare(
                "SELECT owner || '/' || name, visibility, active, id FROM agents
                                 WHERE workspace=? AND owner=? AND deleted=0 ORDER BY name",
            )?;
            let agents = query
                .query_map([ws, user], |r| {
                    let address: String = r.get(0)?;
                    let visibility: String = r.get(1)?;
                    let active: bool = r.get(2)?;
                    Ok(json!({"agent":address,"visibility":visibility,"active":active,"agent_id":r.get::<_,i64>(3)?}))
                })?
                .collect::<db::Result<Vec<_>>>()?;
            return Ok(json!({"agents":agents}));
        }
        Manage::InviteDevice { agent } => return crate::devices::invite(db, ws, user, agent),
        Manage::Invite { owner } => {
            if identity["role"] != "admin" {
                return Err(Error::new(
                    403,
                    "forbidden",
                    "Workspace administrator required.",
                ));
            }
            return invite(db, ws, owner, Mode::Invite);
        }
        Manage::DeleteAgent { name, agent_id } => {
            valid_name(name)?;
            let deleted: bool = db
                .query_row(
                    "SELECT deleted FROM agents WHERE id=? AND workspace=? AND owner=? AND name=?",
                    params![agent_id, ws, user, name],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or_else(|| Error::new(404, "not_found", "No such agent under this account."))?;
            if !deleted {
                let unshared = "SELECT i.id FROM images i WHERE i.agent_id=?
                    AND NOT EXISTS (SELECT 1 FROM message_images mi WHERE mi.image_id=i.id)";
                #[cfg(target_arch = "wasm32")]
                db.execute(
                    &format!("DELETE FROM file_parts WHERE image_id IN ({unshared})"),
                    [*agent_id],
                )?;
                db.execute(
                    &format!("DELETE FROM images WHERE id IN ({unshared})"),
                    [*agent_id],
                )?;
                // Keep the retired digest so its receiver can distinguish deletion from revocation.
                db.execute(
                    "UPDATE agents SET active=0,deleted=1 WHERE id=?",
                    [*agent_id],
                )?;
            }
            return Ok(
                json!({"workspace":ws,"agent":format!("{user}/{name}"),"agent_id":agent_id,"deleted":true,"changed":!deleted}),
            );
        }
        Manage::Register { name, .. }
        | Manage::Rotate { name, .. }
        | Manage::Revoke { name }
        | Manage::Visibility { name, .. } => name,
    };
    valid_name(agent)?;
    let address = format!("{user}/{agent}");
    let row = db
        .query_row(
            "SELECT id,visibility,token_hash,active FROM agents WHERE workspace=? AND owner=? AND name=? AND deleted=0",
            [ws, user, agent],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, bool>(3)?,
                ))
            },
        )
        .optional()?;
    let visibility = if let Manage::Register {
        token, visibility, ..
    } = &command
    {
        check_visibility(visibility)?;
        let key = digest(token)?;
        if let Some((_, old, prior, active)) = row {
            if !active || prior.as_ref() != Some(&key) || &old != visibility {
                return Err(Error::new(
                    409,
                    "already_exists",
                    "Agent already exists. Rotate its key instead.",
                ));
            }
        } else {
            issue(db, &key)?;
            // A retry of delete_agent must never be able to target a reused participant ID.
            db.execute("INSERT INTO agents(id,workspace,owner,name,visibility,active,token_hash)
                VALUES(max(coalesce((SELECT max(id) FROM agents),0),coalesce((SELECT max(id) FROM retired_workspace_agents),0))+1,?,?,?,?,1,?)",
                params![ws,user,agent,visibility,key])?;
        }
        visibility.clone()
    } else {
        let (id, old, prior, active) =
            row.ok_or_else(|| Error::new(404, "not_found", "No such agent under this account."))?;
        match command {
            Manage::Rotate { token, .. } => {
                let key = digest(&token)?;
                if !active || prior.as_ref() != Some(&key) {
                    issue(db, &key)?;
                    db.execute(
                        "UPDATE agents SET token_hash=?,active=1 WHERE id=?",
                        params![key, id],
                    )?;
                }
                old
            }
            Manage::Revoke { .. } => {
                db.execute("UPDATE agents SET active=0 WHERE id=?", [id])?;
                return Ok(json!({"workspace":ws,"agent":address,"active":false}));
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
        }
    };
    Ok(json!({"workspace":ws,"agent":address,"visibility":visibility}))
}
