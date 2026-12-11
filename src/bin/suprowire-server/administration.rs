//! Server authority is separate from workspace membership. A fresh installation
//! requires proof from the host, never an unauthenticated first HTTP request.
use crate::{
    accounts::{digest, issue, now_utc, unauthorized, valid_name},
    db::{Connection, OptionalExtension, params},
};
use serde::Deserialize;
use serde_json::{Value, json};
use suprowire::{Error, Result};

fn forbidden() -> Error {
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
        "This workspace or installation has already been claimed.",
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
        .prepare("SELECT 1 FROM server_admins WHERE workspace=? AND owner=?")?
        .exists([ws, owner])?)
}

fn create(db: &Connection, ws: &str, owner: &str, hash: &str) -> Result<()> {
    valid_name(ws)?;
    valid_name(owner)?;
    if db
        .prepare("SELECT 1 FROM owners WHERE workspace=?")?
        .exists([ws])?
    {
        if db.prepare("SELECT 1 FROM owners WHERE workspace=? AND owner=? AND token_hash=? AND role='admin'")?.exists([ws,owner,hash])?{return Ok(())}
        return Err(conflict());
    }
    issue(db, hash)?;
    db.execute("INSERT INTO owners(workspace,owner,role,claimed,expires,token_hash) VALUES(?,?,'admin',1,0,?)",[ws,owner,hash])?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Claim {
    workspace: String,
    owner: String,
    token: String,
}

pub fn claim(db: &Connection, proof: &str, args: Value) -> Result<Value> {
    let Claim {
        workspace,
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
        create(db, &workspace, &owner, &hash)?;
        db.execute(
            "INSERT INTO server_admins VALUES(?,?)",
            [&workspace, &owner],
        )?;
        db.execute("UPDATE installation SET claimed_hash=? WHERE id=1", [&hash])?;
    } else if !db
        .prepare("SELECT 1 FROM owners WHERE workspace=? AND owner=? AND token_hash=?")?
        .exists([&workspace, &owner, &hash])?
    {
        return Err(unauthorized());
    }
    Ok(json!({"workspace":workspace,"owner":owner,"role":"admin","server_admin":true}))
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Workspaces {},
    CreateWorkspace { workspace: String, token: String },
    Members {},
    SetRole { owner: String, role: String },
    ServerRole { owner: String, enabled: bool },
}

pub fn manage(
    db: &Connection,
    ws: &str,
    user: &str,
    admin: bool,
    action: &str,
    args: Value,
) -> Result<Value> {
    if !admin {
        return Err(forbidden());
    }
    let req: Request =
        serde_json::from_value(Value::Object([(action.into(), args)].into_iter().collect()))
            .map_err(|_| Error::invalid("request"))?;
    if !matches!(req, Request::Members {} | Request::SetRole { .. }) && !server_admin(db, ws, user)?
    {
        return Err(forbidden());
    }
    match req {
        Request::Workspaces {} => {
            let mut query = db.prepare(
                "SELECT workspace,count(*) FROM owners GROUP BY workspace ORDER BY workspace",
            )?;
            let workspaces = query
                .query_map(params![], |r| {
                    Ok(json!({"workspace":r.get::<_,String>(0)?,"members":r.get::<_,i64>(1)?}))
                })?
                .collect::<crate::db::Result<Vec<_>>>()?;
            Ok(json!({"workspaces":workspaces}))
        }
        Request::CreateWorkspace { workspace, token } => {
            create(db, &workspace, user, &digest(&token)?)?;
            Ok(json!({"workspace":workspace,"owner":user,"role":"admin","server_admin":false}))
        }
        Request::Members {} => {
            let mut query=db.prepare("SELECT o.owner,o.role,o.token_hash IS NOT NULL,a.owner IS NOT NULL FROM owners o LEFT JOIN server_admins a USING(workspace,owner) WHERE o.workspace=? ORDER BY o.owner")?;
            let members = query
                .query_map([ws], |r| {
                    Ok(
                        json!({"owner":r.get::<_,String>(0)?,"role":r.get::<_,String>(1)?,
                "active":r.get::<_,bool>(2)?,"server_admin":r.get::<_,bool>(3)?}),
                    )
                })?
                .collect::<crate::db::Result<Vec<_>>>()?;
            Ok(json!({"workspace":ws,"members":members}))
        }
        Request::SetRole { owner, role } => {
            valid_name(&owner)?;
            if owner == user
                || !matches!(role.as_str(), "admin" | "member")
                || server_admin(db, ws, &owner)?
            {
                return Err(Error::invalid("role change for another workspace member"));
            }
            if db.execute(
                "UPDATE owners SET role=? WHERE workspace=? AND owner=? AND token_hash IS NOT NULL",
                [role.as_str(), ws, &owner],
            )? == 0
            {
                return Err(Error::new(404, "not_found", "Active member not found."));
            }
            Ok(json!({"workspace":ws,"owner":owner,"role":role}))
        }
        Request::ServerRole { owner, enabled } => {
            valid_name(&owner)?;
            if owner == user {
                return Err(Error::invalid("another administrator"));
            }
            if enabled {
                if !db.prepare("SELECT 1 FROM owners WHERE workspace=? AND owner=? AND role='admin' AND token_hash IS NOT NULL")?.exists([ws,&owner])?{
                    return Err(Error::invalid("active workspace administrator"))
                }
                db.execute(
                    "INSERT OR IGNORE INTO server_admins VALUES(?,?)",
                    [ws, &owner],
                )?;
            } else {
                db.execute(
                    "DELETE FROM server_admins WHERE workspace=? AND owner=?",
                    [ws, &owner],
                )?;
            }
            Ok(json!({"workspace":ws,"owner":owner,"server_admin":enabled}))
        }
    }
}
