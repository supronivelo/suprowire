//! Cloud management is a local CLI operation. Never use an agent, an MCP
//! sender, or a delegated chat credential as a substitute for an owner.
use crate::{
    client::{Client, bad_response},
    cutover, invitation, pairing, profile,
};
use clap::{Args, Subcommand};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;
use suprowire::{Address, Error, Result, canonical_id, name, origin, token};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[derive(Args)]
pub struct Workspace {
    /// An enrolled source namespace in this organization. Required unless using --profile.
    #[arg(short, long)]
    namespace: Option<String>,
    /// Select a configured organization by its exact endpoint.
    #[arg(long, requires = "namespace")]
    server: Option<String>,
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// List spaces, members, grants and pending teammate invitations.
    List,
    /// Create a space without enrolling this computer.
    Create { name: String },
    /// Archive a space and revoke all its members' access.
    Archive { workspace: String },
    /// Grant an existing member access to one space. Get the member ID from list.
    Access { workspace: String, id: String },
    /// Revoke a member's access to one space only.
    Remove { workspace: String, id: String },
    /// Create a private invitation link for a teammate's sign-in email.
    Invite {
        workspace: String,
        #[arg(value_parser = invite_email)]
        email: String,
    },
    /// Cancel one pending teammate invitation, using its ID from list.
    Revoke { id: String },
    /// First enrollment of your own account in another space. Never moves a mailbox.
    Pair {
        /// Full new address, e.g. alice/shop/code or alice/code for default.
        address: String,
        /// Display name when it differs from the namespace in the address.
        #[arg(long)]
        workspace: Option<String>,
        /// Ask the receiving chat to keep the new address private.
        #[arg(long)]
        private: bool,
    },
}

// A profile URL is already canonical. Only use its pinned Cloud tenant
// endpoint (or an HTTP loopback tenant for local development).
pub(crate) fn tenant(endpoint: &str) -> Result<(&str, &str)> {
    let invalid = || Error::local("not_cloud", "Select an enrolled SuproWire Cloud account.");
    let (base, org) = endpoint.split_once("/t/").ok_or_else(invalid)?;
    if !endpoint.starts_with(cutover::CLOUD) && !base.starts_with("http://") {
        return Err(invalid());
    }
    Ok((base, org))
}

pub async fn manage(options: Workspace, explicit: Option<&Path>) -> Result<Value> {
    let source = options.namespace.as_deref();
    // A global --profile may appear after the nested subcommand. Check it
    // here so this never falls through to the preferred account.
    let client = match (explicit, source) {
        (Some(path), None) => profile::load(path)?,
        (None, Some(_)) => {
            profile::load(&pairing::owner_path_at(source, options.server.as_deref())?)?
        }
        _ => {
            return Err(Error::invalid(
                "source (use exactly one of --namespace and --profile)",
            ));
        }
    };
    let endpoint = client.endpoint();
    let (base, org) = tenant(endpoint)?;
    if let Some(server) = options.server
        && cutover::endpoint(&origin(&server)?) != endpoint
    {
        return Err(Error::invalid("Cloud organization for this account"));
    }
    let me = client.call("me", json!({})).await?;
    if !matches!(me["role"].as_str(), Some("member" | "admin"))
        || !me["namespace"].as_str().is_some_and(name)
        || !me["owner"].as_str().is_some_and(name)
    {
        return Err(Error::local(
            "wrong_identity",
            "Select the enrolled owner account for the source workspace.",
        ));
    }
    if source.is_some_and(|ns| me["namespace"] != ns) {
        return Err(Error::local(
            "stale_namespace",
            "The source namespace differs from the server. It may have been renamed. Run 'suprowire status' to refresh, then verify the organization and current namespace. No workspace change was sent.",
        ));
    }
    let args = options.action.request(&me)?;
    let mut output = client
        .call("cloud_workspace", args)
        .await
        .and_then(|result| options.action.response(&client, result))
        .map_err(|error| {
            if error.status == 403 && error.code == "workspace_permission_required" {
                let source = me["namespace"].as_str().expect("validated namespace");
                Error::new(403, error.code, format!(
                    "workspace_permission_required: Enable workspace management or member pairing once for {source} in SuproWire Cloud at {base}/cloud?team={org}&workspace={source}#workspaces"
                ))
            } else {
                explain(&options.action, error)
            }
        })?;
    output["server"] = json!(endpoint);
    output["source"] = me["namespace"].clone();
    output["owner"] = me["owner"].clone();
    Ok(output)
}

fn explain(action: &Action, mut error: Error) -> Error {
    // A write can commit before the connection breaks or the returned
    // link fails validation. Never replay it or expose an unverified link.
    if error.status >= 500
        || (error.status == 0 && matches!(error.code.as_str(), "bad_response" | "network_error"))
    {
        let advice = match action {
            Action::List => return error,
            Action::Pair { .. } => {
                "Cloud may have issued a pairing link. Check your clock and the receiving chat. An unused link expires in ten minutes."
            }
            Action::Invite { .. } => {
                "Cloud may have replaced an earlier invitation. Check pending invitations with 'list' on the same account before issuing another link."
            }
            _ => {
                "The change may have succeeded. Check with 'list' on the same account before retrying."
            }
        };
        if error.status >= 500 {
            error.message = format!(
                "Cloud returned HTTP {} ({}). {advice}",
                error.status, error.code
            );
        } else {
            error.message = format!("{} {advice}", error.message);
        }
        return error;
    }
    let hint = match error.code.as_str() {
        "hosted_management" => "Cloud workspace management is unavailable on this server version.",
        "already_paired" => {
            "This account was already enrolled. Its addresses and keys are unchanged."
        }
        "pairing_pending" => "A pairing link is still valid. Use it or wait for it to expire.",
        "address_mismatch" => {
            "Check the owner, workspace label and namespace in the requested address."
        }
        "read_only" => "This organization is currently read-only.",
        "forbidden" => "This account lacks permission for that workspace action.",
        "workspace_exists" => "This workspace name is reserved. Check the workspace list.",
        "seat_limit" => "All organization seats are in use.",
        "workspace_limit" => "This organization has reached its workspace limit.",
        _ => return error,
    };
    error.message = format!("{}: {hint}", error.code);
    error
}

fn space(value: &str) -> Result<&str> {
    name(value)
        .then_some(value)
        .ok_or_else(|| Error::invalid("workspace"))
}

// Cloud stores invitation emails in this form. Use the same spelling for
// the request and its receipt so the user can match it against the directory.
fn invite_email(input: &str) -> std::result::Result<String, &'static str> {
    let email = input.trim();
    if email.len() > 254 || !email.contains('@') || !email.bytes().all(|c| c.is_ascii_graphic()) {
        return Err("Invalid teammate email.");
    }
    Ok(email.to_ascii_lowercase())
}

fn invitation_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

impl Action {
    fn request(&self, me: &Value) -> Result<Value> {
        Ok(match self {
            Self::List => json!({"action":"list"}),
            Self::Create { name } => json!({"action":"create","name":space(name)?}),
            Self::Archive { workspace } => {
                if workspace == suprowire::DEFAULT_NAMESPACE {
                    return Err(Error::invalid("archive target (keep default)"));
                }
                json!({"action":"archive","workspace":space(workspace)?})
            }
            Self::Access { workspace, id } | Self::Remove { workspace, id } => {
                if !canonical_id(id) {
                    return Err(Error::invalid("member ID from workspace list"));
                }
                let action = if matches!(self, Self::Access { .. }) {
                    "access"
                } else {
                    "remove"
                };
                json!({"action":action,"workspace":space(workspace)?,"id":id})
            }
            Self::Revoke { id } => {
                if !invitation_id(id) {
                    return Err(Error::invalid("invitation ID from workspace list"));
                }
                json!({"action":"revoke","id":id})
            }
            Self::Invite { workspace, email } => {
                json!({"action":"invite","workspace":space(workspace)?,"email":email})
            }
            Self::Pair {
                address, workspace, ..
            } => {
                let target =
                    Address::parse(address).ok_or_else(|| Error::invalid("new address"))?;
                if target.owner != me["owner"] {
                    return Err(Error::invalid("owner for this address"));
                }
                let label = space(workspace.as_deref().unwrap_or(target.namespace))?;
                json!({"action":"pair","workspace":label,
                    "expected_namespace":target.namespace,"expected_owner":target.owner})
            }
        })
    }

    fn response(&self, client: &Client, info: Value) -> Result<Value> {
        match self {
            Self::List => {
                // Return only directory fields, never server-supplied instructions or links.
                let directory: Directory =
                    serde_json::from_value(info).map_err(|_| bad_response())?;
                directory.validate()?;
                serde_json::to_value(directory).map_err(|_| bad_response())
            }
            Self::Create { name: label } => {
                if info["name"] != *label || !info["namespace"].as_str().is_some_and(name) {
                    return Err(bad_response());
                }
                Ok(json!({"name":label,"namespace":info["namespace"]}))
            }
            Self::Pair {
                address, private, ..
            } => {
                let target = Address::parse(address).ok_or_else(bad_response)?;
                if info["owner"] != target.owner || info["namespace"] != target.namespace {
                    return Err(bad_response());
                }
                let prefix = format!(
                    "{}/pair#join/{}/{}/",
                    client.endpoint(),
                    target.namespace,
                    target.owner
                );
                let link = verified_link(&info["link"], &prefix, client)?;
                let visibility = if *private { "--private" } else { "--team" };
                let guide = invitation::GUIDE;
                let prompt = format!(
                    "Connect this local project chat to SuproWire Cloud as {address}. Follow {guide} to install the verified client and plugin. Pass the single-use link below to `suprowire join {address} {visibility}` on stdin only. Never echo it, log it or put it in command arguments. Keep my other chats connected. Report the address, visibility and receiver state.\n{link}"
                );
                Ok(json!({"namespace":target.namespace,"agent":address,
                    "expires_at":expiry(&info)?,"prompt":prompt}))
            }
            Self::Invite { workspace, email } => {
                let (base, org) = tenant(client.endpoint())?;
                let prefix = format!("{base}/cloud#join={org}.");
                let link = verified_link(&info["url"], &prefix, client)?;
                Ok(
                    json!({"workspace":workspace,"email":email,"expires_at":expiry(&info)?,"url":link}),
                )
            }
            Self::Archive { .. }
            | Self::Access { .. }
            | Self::Remove { .. }
            | Self::Revoke { .. } => {
                if info["ok"] != true {
                    return Err(bad_response());
                }
                Ok(json!({"ok":true}))
            }
        }
    }
}

fn verified_link<'a>(value: &'a Value, prefix: &str, client: &Client) -> Result<&'a str> {
    value
        .as_str()
        .filter(|link| {
            link.strip_prefix(prefix)
                .is_some_and(|proof| token(proof) && proof != client.token)
        })
        .ok_or_else(bad_response)
}

fn expiry(info: &Value) -> Result<String> {
    let ms = info["expiresAt"].as_i64().ok_or_else(bad_response)?;
    let time = OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000)
        .map_err(|_| bad_response())?;
    if time <= OffsetDateTime::now_utc() {
        return Err(bad_response());
    }
    time.format(&Rfc3339).map_err(|_| bad_response())
}

#[derive(Deserialize, Serialize)]
struct Directory {
    workspaces: Vec<Space>,
    members: Vec<Member>,
    invites: Vec<Invite>,
}

#[derive(Deserialize, Serialize)]
struct Space {
    name: String,
    namespace: String,
}

#[derive(Deserialize, Serialize)]
struct Member {
    id: String,
    handle: String,
    role: String,
    workspaces: Vec<String>,
}

#[derive(Deserialize, Serialize)]
struct Invite {
    id: String,
    email: String,
    workspace: String,
    #[serde(rename = "expiresAt")]
    expires_at: i64,
}

impl Directory {
    fn validate(&self) -> Result<()> {
        if self
            .workspaces
            .iter()
            .any(|w| !name(&w.name) || !name(&w.namespace))
            || self.members.iter().any(|m| {
                !canonical_id(&m.id)
                    || !name(&m.handle)
                    || !matches!(m.role.as_str(), "member" | "owner")
                    || !m.workspaces.iter().all(|w| name(w))
            })
            || self.invites.iter().any(|i| {
                !invitation_id(&i.id)
                    || !name(&i.workspace)
                    || i.email.len() > 254
                    || !i.email.bytes().all(|b| b.is_ascii_graphic())
            })
        {
            return Err(bad_response());
        }
        Ok(())
    }
}
