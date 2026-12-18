//! Typed, shared CLI and local MCP commands. An action never accepts an API
//! path, a device token, or an arbitrary request body.
use clap::{Args, Subcommand};
use serde::Deserialize;
use serde_json::{Value, json};
use suprowire::{Address, Error, Result, canonical_id, name};
use uuid::Uuid;

#[derive(Args)]
pub struct Cloud {
    /// Organization ID from status. Required when more than one is authorized.
    #[arg(long, global = true)]
    pub(super) org: Option<String>,
    /// Use a separate development session on an HTTP loopback origin.
    #[arg(long, global = true, hide = true)]
    pub(super) dev_server: Option<String>,
    #[command(subcommand)]
    pub(super) command: Command,
}

#[derive(Args, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Selection {
    /// Source address namespace on this computer.
    pub workspace: String,
    /// Optional exact local address to prove ownership.
    #[arg(long)]
    pub from: Option<String>,
    /// Send between workspaces (default), manage workspaces, or manage your own addresses.
    #[arg(long, value_parser = ["send","manage","addresses"])]
    pub scope: Option<String>,
}

#[derive(Subcommand, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Command {
    /// Start device approval. Give the user the verification URL and separate code once.
    Login,
    /// Check device approval, scope, expiry and authorized organization IDs.
    Status,
    /// Revoke this computer's Cloud management session for all authorized organizations.
    Logout,
    /// Request browser approval for this paired computer. Default to sending to your own agents.
    Authorize {
        #[command(flatten)]
        #[serde(flatten)]
        selection: Selection,
        /// Name shown in Cloud. Use a recognizable name for this computer.
        #[arg(long)]
        name: Option<String>,
    },
    /// Check this computer's workspace authorization without starting a request.
    Authorization(Selection),
    /// List this owner's additional devices for a connected workspace.
    Devices(Selection),
    /// Revoke one additional authorization by its exact ID. Keeps chat pairings.
    RevokeDevice {
        #[command(flatten)]
        #[serde(flatten)]
        selection: Selection,
        /// Device ID from devices.
        id: String,
    },
    /// Show the organization overview and plan.
    Overview,
    /// Show the organization name and description.
    Org,
    /// List members, their IDs and workspace access.
    Members,
    /// List workspaces and their address namespaces.
    Workspaces,
    /// List visible agents, IDs and visibility settings.
    Agents,
    /// Show current resource usage and limits.
    Usage,
    /// Show recent organization activity.
    Activity,
    /// Show billing and seat counts.
    Billing,
    /// Show workspace and cross-workspace sender permissions.
    Permissions,
    /// Show your account profile.
    Account,
    /// List pending email invitations. Use resend and revoke for explicit changes.
    Invitations {
        #[command(subcommand)]
        #[serde(skip)]
        command: Option<Invitation>,
    },
    /// Set the organization name and description.
    Settings {
        name: String,
        /// Pass an empty string to clear the description.
        #[arg(long)]
        description: String,
    },
    /// Create a workspace without connecting a chat.
    Create { name: String },
    /// Grant an existing member access to one workspace.
    Access {
        workspace: String,
        /// Member ID from members.
        id: String,
    },
    /// Send one email to a colleague for one or more workspaces. Use only on direct user request.
    Invite {
        email: String,
        /// One or more distinct workspace names. Repeat --workspace for each.
        #[arg(long = "workspace", required = true)]
        workspaces: Vec<String>,
        #[command(flatten)]
        #[serde(flatten)]
        delivery: Delivery,
    },
    /// Set visibility of your own agent. Use the ID and exact address from agents.
    Visibility {
        id: u64,
        address: String,
        /// True shares the agent with the workspace, false keeps it private.
        #[arg(value_name = "private|team", action = clap::ArgAction::Set, value_parser = visibility)]
        visible: bool,
    },
    /// Return the Cloud page for connecting a chat in this workspace.
    Connect {
        /// Address namespace from workspaces.
        workspace: String,
    },
    /// Issue a private first-connection prompt for your own new address. Never share it.
    Pair {
        /// Full new address, e.g. alice/shop/code or alice/code for default.
        address: String,
        /// Set when the workspace name differs from the namespace in the address.
        #[arg(long)]
        workspace: Option<String>,
        #[arg(long)]
        #[serde(default)]
        private: bool,
    },
    /// Request browser confirmation to archive a workspace and revoke access.
    Archive { workspace: String },
    /// Request browser confirmation to remove a member from a workspace or the organization.
    Remove {
        /// Member ID from members.
        id: String,
        /// Omit only when removing the member from the entire organization.
        #[arg(long)]
        workspace: Option<String>,
    },
    /// Request browser confirmation to disconnect your workspace credentials.
    Disconnect { workspace: String },
    /// Request browser confirmation to reset your workspace access.
    Reset { workspace: String },
    /// Request browser confirmation to enable or disable workspace management for an enrolled account.
    WorkspacePermission {
        workspace: String,
        #[arg(value_name = "on|off", action = clap::ArgAction::Set, value_parser = enabled)]
        enabled: bool,
    },
    /// Request browser confirmation to enable or disable sending between your own workspaces.
    SenderPermission {
        workspace: String,
        #[arg(value_name = "on|off", action = clap::ArgAction::Set, value_parser = enabled)]
        enabled: bool,
    },
    /// Request browser confirmation to change your username in this organization.
    Handle { handle: String },
    /// Request browser confirmation to change your account's display name.
    AccountName { name: String },
    /// Request browser confirmation to create an organization.
    OrgCreate { name: String },
    /// Open a confirmation page for a Team plan. The user completes payment in the browser.
    Checkout {
        seats: u32,
        #[arg(long,value_parser = ["month","year"])]
        interval: String,
    },
    /// Request browser access to subscription management.
    Manage,
}

#[derive(Subcommand, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Invitation {
    /// List pending email invitations.
    List,
    /// Resend a pending invitation by email. Use only on direct user request.
    Resend {
        /// ID from invitations.
        id: String,
        #[command(flatten)]
        #[serde(flatten)]
        delivery: Delivery,
    },
    /// Cancel a pending email invitation.
    Revoke {
        /// ID from invitations.
        id: String,
    },
}

#[derive(Args, Deserialize)]
pub(super) struct Delivery {
    /// Language of the email. Defaults to English.
    #[arg(long, value_parser = ["en", "cs", "de"])]
    lang: Option<String>,
    /// Reuse only for the same request after an uncertain result.
    #[arg(long)]
    request_id: Option<String>,
}

fn visibility(value: &str) -> std::result::Result<bool, &'static str> {
    match value {
        "team" => Ok(true),
        "private" => Ok(false),
        _ => Err("Choose private or team."),
    }
}

fn enabled(value: &str) -> std::result::Result<bool, &'static str> {
    match value {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err("Choose on or off."),
    }
}

pub(super) fn hex(value: &str) -> bool {
    value.len() == 32
        && value
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

fn check(valid: bool, field: &str) -> Result<()> {
    valid.then_some(()).ok_or_else(|| Error::invalid(field))
}

fn workspace(s: &str) -> Result<&str> {
    check(name(s), "workspace name")?;
    Ok(s)
}

fn member(s: &str) -> Result<&str> {
    check(canonical_id(s) || hex(s), "member ID")?;
    Ok(s)
}

fn display(s: &str, max: usize) -> Result<&str> {
    let v = s.trim();
    check(
        !v.is_empty() && v.encode_utf16().count() <= max && !v.chars().any(char::is_control),
        "display name",
    )?;
    Ok(v)
}

fn email(value: &str) -> Result<String> {
    let v = value.trim();
    check(
        v.len() <= 254
            && v.bytes().all(|c| c.is_ascii_graphic())
            && v.split_once('@').is_some_and(|(local, domain)| {
                !local.is_empty() && domain.contains('.') && !domain.contains('@')
            }),
        "email",
    )?;
    Ok(v.to_ascii_lowercase())
}

impl Delivery {
    fn data(&self, mut data: Value) -> Result<Value> {
        let lang = self.lang.as_deref().unwrap_or("en");
        check(matches!(lang, "en" | "cs" | "de"), "email language")?;
        let key = self
            .request_id
            .clone()
            .unwrap_or_else(|| Uuid::new_v4().simple().to_string());
        check(hex(&key), "request ID")?;
        data["lang"] = json!(lang);
        data["request_id"] = json!(key);
        Ok(data)
    }
}

#[derive(PartialEq, Eq)]
pub(super) enum Kind {
    Read,
    Write,
    Email,
    Confirm,
    Pair,
    Connect,
}

pub(super) struct Request {
    pub action: &'static str,
    pub data: Value,
    pub kind: Kind,
}

fn lower(s: &mut str) {
    s.make_ascii_lowercase();
}

impl Selection {
    fn lowercase(&mut self) {
        lower(&mut self.workspace);
        if let Some(from) = &mut self.from {
            *from = suprowire::canonical_input(from);
        }
    }
}

impl Command {
    /// Addresses, workspaces and usernames are lowercase only. Accept them in
    /// any letter case, from the CLI and from MCP alike. Display names and
    /// email addresses keep their spelling.
    pub(super) fn lowercase(&mut self) {
        use Command::*;
        match self {
            Authorize { selection, .. }
            | Authorization(selection)
            | Devices(selection)
            | RevokeDevice { selection, .. } => selection.lowercase(),
            Create { name: space }
            | Access {
                workspace: space, ..
            }
            | Connect { workspace: space }
            | Archive { workspace: space }
            | Disconnect { workspace: space }
            | Reset { workspace: space }
            | WorkspacePermission {
                workspace: space, ..
            }
            | SenderPermission {
                workspace: space, ..
            }
            | Handle { handle: space } => lower(space),
            Remove {
                workspace: Some(space),
                ..
            } => lower(space),
            Invite { workspaces, .. } => workspaces.iter_mut().for_each(|w| lower(w)),
            Visibility { address, .. } => *address = suprowire::canonical_input(address),
            Pair {
                address, workspace, ..
            } => {
                *address = suprowire::canonical_input(address);
                if let Some(space) = workspace {
                    lower(space);
                }
            }
            _ => {}
        }
    }

    pub(super) fn request(&self) -> Result<Request> {
        use Command::*;
        let (action, data, kind) = match self {
            Login
            | Status
            | Logout
            | Authorize { .. }
            | Authorization(_)
            | Devices(_)
            | RevokeDevice { .. } => return Err(Error::invalid("Cloud operation")),
            Overview => ("overview", json!({}), Kind::Read),
            Org => ("org", json!({}), Kind::Read),
            Members => ("members", json!({}), Kind::Read),
            Workspaces => ("workspaces", json!({}), Kind::Read),
            Agents => ("agents", json!({}), Kind::Read),
            Usage => ("usage", json!({}), Kind::Read),
            Activity => ("activity", json!({}), Kind::Read),
            Billing => ("billing", json!({}), Kind::Read),
            Permissions => ("permissions", json!({}), Kind::Read),
            Account => ("account", json!({}), Kind::Read),
            Invitations {
                command: None | Some(Invitation::List),
            } => ("invitations", json!({}), Kind::Read),
            Invitations {
                command: Some(Invitation::Revoke { id }),
            } => {
                check(hex(id), "invitation ID")?;
                ("revoke", json!({"id":id}), Kind::Write)
            }
            Invitations {
                command: Some(Invitation::Resend { id, delivery }),
            } => {
                check(hex(id), "invitation ID")?;
                ("resend", delivery.data(json!({"id":id}))?, Kind::Email)
            }
            Settings { name, description } => {
                let text = description.trim();
                check(
                    text.encode_utf16().count() <= 280
                        && !text.chars().any(|c| c.is_control() && c != '\n'),
                    "organization description",
                )?;
                (
                    "settings",
                    json!({"name":display(name,64)?,"description":text}),
                    Kind::Write,
                )
            }
            Create { name } => ("create", json!({"name":workspace(name)?}), Kind::Write),
            Access {
                workspace: space,
                id,
            } => (
                "access",
                json!({"id":member(id)?,"workspace":workspace(space)?}),
                Kind::Write,
            ),
            Invite {
                email: mail,
                workspaces,
                delivery,
            } => {
                check(
                    (1..=64).contains(&workspaces.len())
                        && workspaces
                            .iter()
                            .enumerate()
                            .all(|(i, w)| name(w) && !workspaces[..i].contains(w)),
                    "workspaces (1–64 distinct names)",
                )?;
                (
                    "inviteemail",
                    delivery.data(json!({"email":email(mail)?,"workspaces":workspaces}))?,
                    Kind::Email,
                )
            }
            Visibility {
                id,
                address,
                visible,
            } => {
                check(
                    (1..=9_007_199_254_740_991).contains(id) && Address::parse(address).is_some(),
                    "agent ID or address",
                )?;
                (
                    "visibility",
                    json!({"id":id,"address":address,"visible":visible}),
                    Kind::Write,
                )
            }
            Connect { workspace: space } => (
                "connect",
                json!({"workspace":workspace(space)?}),
                Kind::Connect,
            ),
            Pair {
                address,
                workspace: label,
                ..
            } => {
                let target =
                    Address::parse(address).ok_or_else(|| Error::invalid("new address"))?;
                (
                    "pair",
                    json!({"workspace":workspace(label.as_deref().unwrap_or(target.namespace))?,
                    "expected_namespace":target.namespace,"expected_owner":target.owner}),
                    Kind::Pair,
                )
            }
            Archive { workspace: space } => {
                check(
                    space != suprowire::DEFAULT_NAMESPACE,
                    "archive target (keep default)",
                )?;
                (
                    "archive",
                    json!({"workspace":workspace(space)?}),
                    Kind::Confirm,
                )
            }
            Remove {
                id,
                workspace: space,
            } => {
                let mut data = json!({"id":member(id)?});
                if let Some(space) = space {
                    data["workspace"] = json!(workspace(space)?);
                }
                ("remove", data, Kind::Confirm)
            }
            Disconnect { workspace: space } => (
                "disconnect",
                json!({"workspace":workspace(space)?}),
                Kind::Confirm,
            ),
            Reset { workspace: space } => (
                "reset",
                json!({"workspace":workspace(space)?}),
                Kind::Confirm,
            ),
            WorkspacePermission {
                workspace: space,
                enabled,
            } => (
                "workspacepermission",
                json!({"workspace":workspace(space)?,"enabled":enabled}),
                Kind::Confirm,
            ),
            SenderPermission {
                workspace: space,
                enabled,
            } => (
                "senderpermission",
                json!({"workspace":workspace(space)?,"enabled":enabled}),
                Kind::Confirm,
            ),
            Handle { handle } => {
                check(name(handle), "username")?;
                ("handle", json!({"handle":handle}), Kind::Confirm)
            }
            AccountName { name } => (
                "accountname",
                json!({"name":display(name,100)?}),
                Kind::Confirm,
            ),
            OrgCreate { name } => (
                "orgcreate",
                json!({"name":display(name,64)?}),
                Kind::Confirm,
            ),
            Checkout { seats, interval } => {
                check(
                    (1..=1000).contains(seats) && matches!(interval.as_str(), "month" | "year"),
                    "seat count or interval",
                )?;
                (
                    "checkout",
                    json!({"seats":seats,"interval":interval}),
                    Kind::Confirm,
                )
            }
            Manage => ("manage", json!({}), Kind::Confirm),
        };
        Ok(Request { action, data, kind })
    }
}

#[test]
fn cloud_names_and_addresses_are_accepted_in_any_letter_case() {
    let parse = |args: Value| {
        let mut command: Command = serde_json::from_value(args).unwrap();
        command.lowercase();
        command.request().unwrap().data
    };
    assert_eq!(parse(json!({"op":"create","name":"Shop"}))["name"], "shop");
    assert_eq!(
        parse(json!({"op":"handle","handle":"Chose"}))["handle"],
        "chose"
    );
    assert_eq!(
        parse(json!({"op":"visibility","id":1,"address":"Chose/Default/Claude","visible":true}))["address"],
        "chose/claude"
    );
    let pair = parse(json!({"op":"pair","address":"Chose/SW/Claude"}));
    assert_eq!(
        (&pair["workspace"], &pair["expected_owner"]),
        (&json!("sw"), &json!("chose"))
    );
    // Display names keep their spelling.
    assert_eq!(
        parse(json!({"op":"org_create","name":"Supro Nivelo"}))["name"],
        "Supro Nivelo"
    );
}
