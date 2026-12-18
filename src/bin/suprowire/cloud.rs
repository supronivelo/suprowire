//! Browser-authorized device sessions independent of all mailbox profiles.
//! Only the browser and the CLI/MCP process share the approval workflow.
mod command;
pub(crate) mod device;
mod mcp;
mod response;

pub use command::Cloud;
use command::{Command, Kind, hex};
pub use mcp::{call, tools};

use crate::{
    client::{CloudConnection, bad_response},
    receiver,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::Read;
use suprowire::{Error, Result, files, token};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Session {
    origin: String,
    device: String,
}

#[derive(Deserialize, Serialize)]
struct Organization {
    id: String,
    name: String,
    role: String,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
enum Status {
    Pending {
        expires_at: i64,
    },
    Active {
        expires_at: i64,
        organizations: Vec<Organization>,
        scope: String,
    },
}

impl Status {
    fn select<'a>(&'a self, org: Option<&str>, kind: &Kind) -> Result<&'a str> {
        let Self::Active {
            organizations,
            scope,
            ..
        } = self
        else {
            return Err(Error::local(
                "device_pending",
                "Complete the approval in your browser and check Cloud status.",
            ));
        };
        let selected = match (organizations.as_slice(), org) {
            ([one], None) => one,
            (_, Some(id)) => organizations
                .iter()
                .find(|item| item.id == id)
                .ok_or_else(|| {
                    Error::local(
                        "unknown_organization",
                        "This device has no access to that organization. Check Cloud status.",
                    )
                })?,
            ([], None) => {
                return Err(Error::local(
                    "no_organization",
                    "This device has no authorized organizations. Check your Cloud access.",
                ));
            }
            _ => {
                return Err(Error::local(
                    "organization_required",
                    "Select an authorized organization from Cloud status. Use --org or org_id.",
                ));
            }
        };
        if scope == "read" && !matches!(kind, Kind::Read | Kind::Connect) {
            return Err(Error::local(
                "manage_required",
                "This device has read-only access.",
            ));
        }
        Ok(&selected.id)
    }
}

async fn status(http: &CloudConnection, session: &Session) -> Result<Status> {
    let v = http
        .post(Some(&session.device), json!({"action":"status"}))
        .await?;
    if v.to_string().contains(&session.device) {
        return Err(bad_response());
    }
    let status: Status = serde_json::from_value(v).map_err(|_| bad_response())?;
    if let Status::Active {
        organizations,
        scope,
        ..
    } = &status
        && (!matches!(scope.as_str(), "read" | "manage")
            || organizations.iter().any(|org| {
                !hex(&org.id)
                    || !matches!(org.role.as_str(), "owner" | "member")
                    || org.name.is_empty()
                    || org.name.chars().any(char::is_control)
            }))
    {
        return Err(bad_response());
    }
    Ok(status)
}

async fn login(http: &CloudConnection, path: &std::path::Path) -> Result<Value> {
    let v = http.post(None, json!({})).await?;
    let id = v["id"]
        .as_str()
        .filter(|v| hex(v))
        .ok_or_else(bad_response)?;
    let code = v["code"]
        .as_str()
        .filter(|v| v.len() == 8 && v.bytes().all(|b| b.is_ascii_digit()))
        .ok_or_else(bad_response)?;
    let expires = v["expires_at"]
        .as_i64()
        .filter(|ms| *ms > 0)
        .ok_or_else(bad_response)?;
    let device = v["token"]
        .as_str()
        .filter(|key| token(key))
        .ok_or_else(bad_response)?;
    // Publish only the credential and its exact origin. The code is shown
    // once to the initiating user and never persisted in the session.
    let session = Session {
        origin: http.base().to_owned(),
        device: device.to_owned(),
    };
    let file = tempfile::NamedTempFile::new_in(files::parent(path))?;
    serde_json::to_writer(file.as_file(), &session)
        .map_err(|_| Error::local("device_storage", "Could not save this device."))?;
    files::publish(&file, path)?;
    Ok(
        json!({"state":"pending","verification_url":format!("{}/cloud?device={id}",http.base()),
        "code":code,"expires_at":expires,
        "instructions":"Open the URL yourself and enter the separate code. Select the organizations and choose Manage if you need to make changes. Approve and check 'suprowire cloud status'. Never forward the code."}),
    )
}

fn invalid_device(e: &Error) -> bool {
    matches!(
        (e.status, e.code.as_str()),
        (401, "unauthorized") | (409, "device_expired")
    )
}

pub async fn manage(mut options: Cloud) -> Result<Value> {
    options.command.lowercase();
    if let Some(action) = device::Action::parse(&options.command) {
        return device::execute(
            action,
            options.org.as_deref(),
            options.dev_server.as_deref(),
        )
        .await;
    }
    let result = run(options).await;
    result.map_err(response::explain)
}

async fn run(
    Cloud {
        org,
        command,
        dev_server,
    }: Cloud,
) -> Result<Value> {
    let device_action = matches!(command, Command::Login | Command::Status | Command::Logout);
    if org.as_deref().is_some_and(|id| !hex(id) || device_action) {
        return Err(Error::invalid(
            "organization ID (omit for login, status and logout)",
        ));
    }
    let request = if device_action {
        None
    } else {
        Some(command.request()?)
    };
    let http = CloudConnection::new(dev_server.as_deref())?;
    let dir = receiver::state_dir(None)?;
    // A development server can never receive the production credential.
    let file = if dev_server.is_some() {
        format!("cloud-dev-{}.json", suprowire::sha256(http.base()))
    } else {
        "cloud-control.json".to_owned()
    };
    let path = dir.join(file);
    // Keep an in-flight call bound to one authorized user even while a
    // different process wants to log out or begin a new approval.
    let lock = files::open(&path.with_extension("lock"), true)?;
    if matches!(command, Command::Login | Command::Logout) {
        lock.try_lock()
    } else {
        lock.try_lock_shared()
    }
    .map_err(|_| {
        Error::local(
            "device_busy",
            "Another Cloud session change is in progress.",
        )
    })?;
    if !path.try_exists()? {
        return match command {
            Command::Login => login(&http, &path).await,
            Command::Status => Ok(json!({"state":"signed_out"})),
            Command::Logout => Ok(json!({"ok":true})),
            _ => Err(Error::local(
                "login_required",
                "Sign in first with 'suprowire cloud login' or suprowire_cloud_login.",
            )),
        };
    }
    let broken = || {
        Error::local(
            "invalid_device",
            "Check the local Cloud session and its origin.",
        )
    };
    let session: Session =
        serde_json::from_reader(files::open(&path, false)?.take(4096)).map_err(|_| broken())?;
    if session.origin != http.base() || !token(&session.device) {
        return Err(broken());
    }
    if matches!(command, Command::Logout) {
        match http
            .post(Some(&session.device), json!({"action":"logout"}))
            .await
        {
            Ok(reply) if reply["ok"] == true => {}
            Err(e) if invalid_device(&e) => {}
            Ok(_) => return Err(bad_response()),
            Err(e) => return Err(e),
        }
        std::fs::remove_file(path)?;
        return Ok(json!({"ok":true}));
    }
    let status = match status(&http, &session).await {
        Err(e) if matches!(command, Command::Login) && invalid_device(&e) => {
            std::fs::remove_file(&path)?;
            return login(&http, &path).await;
        }
        reply => reply?,
    };
    if matches!(command, Command::Login) {
        return Err(Error::local(
            "device_exists",
            "A Cloud device session already exists. Check 'suprowire cloud status'.",
        ));
    }
    let Some(request) = request else {
        return serde_json::to_value(status).map_err(|_| bad_response());
    };
    let org = status.select(org.as_deref(), &request.kind)?;
    if request.kind == Kind::Connect {
        let workspace = request.data["workspace"]
            .as_str()
            .ok_or_else(bad_response)?;
        return Ok(
            json!({"url":format!("{}/cloud?team={org}&workspace={workspace}#agents",http.base())}),
        );
    }
    let payload = json!({"action":request.action,"org_id":org,"data":request.data});
    http.post(Some(&session.device), payload)
        .await
        .and_then(|v| response::verified(&command, &request, &session, org, v))
        .map_err(|e| response::uncertain(&request, e))
}
