//! A local-only setup path. No owner action is part of the chat-facing MCP catalog.
use crate::{
    client::{Client, bad_response},
    install,
    pairing::{self, Destination, Host},
    profile,
};
use clap::{Args, Subcommand};
use serde_json::{Value, json};
use std::{
    env,
    path::{Path, PathBuf},
};
use suprowire::{Error, Result, name, sha256, token};

pub(crate) fn private_dir(url: &str) -> Result<PathBuf> {
    let base = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::home_dir().map(|p| p.join(".local/share")))
        .ok_or_else(|| Error::invalid("home directory"))?;
    Ok(base.join("suprowire").join(&sha256(url)[..16]))
}
/// First setup of a new self-hosted server with the installation key from `suprowire-server first-key`.
pub async fn first_install(
    mut dest: Destination,
    server: &str,
    proof: &str,
    owner: Option<String>,
    installed: bool,
) -> Result<Value> {
    let url = crate::cutover::setup_origin(server)?;
    let host = Host::detect(dest.client)?;
    host.session(None)?;
    let address = dest.requested()?;
    let namespace = address
        .map(|a| a.namespace)
        .or(dest.workspace.as_deref())
        .unwrap_or(suprowire::DEFAULT_NAMESPACE)
        .to_owned();
    if !token(proof) {
        return Err(Error::invalid("installation key"));
    }
    let owner = owner
        .or_else(|| address.map(|a| a.owner.to_owned()))
        .or_else(|| env::var("USER").ok().filter(|s| name(s)))
        .unwrap_or_else(|| "admin".into());
    if !name(&owner) || address.is_some_and(|a| a.owner != owner) {
        return Err(Error::invalid("owner"));
    }
    let path = private_dir(&url)?.join(&namespace).join("owner.json");
    if !path.try_exists()? {
        let client = Client::new(&url, proof.into())?;
        profile::provision(
            &client,
            &path,
            "claim",
            json!({"namespace":namespace,"owner":owner}),
        )
        .await?;
    }
    let saved = profile::load(&path)?;
    if saved.identity() != url {
        return Err(Error::invalid("saved server"));
    }
    let info = saved.call("me", json!({})).await?;
    if info["namespace"] != namespace || info["owner"] != owner || info["server_admin"] != true {
        return Err(Error::invalid("server administrator"));
    }
    pairing::remember_owner(&path, &info)?;
    dest.workspace = Some(namespace);
    dest.client = Some(host);
    if !installed {
        install::install(vec![host]).await?;
    }
    let mut result = pairing::connect(dest, None, Some(&url)).await?;
    result["server_admin"] = json!(true);
    Ok(result)
}

#[derive(Args)]
pub struct Workspace {
    /// Select the exact server URL or Cloud organization endpoint.
    #[arg(long, requires="workspace", conflicts_with_all=["chat","profile"])]
    server: Option<String>,
    /// Local owner account to use. Defaults to the primary workspace.
    #[arg(short, long, conflicts_with = "profile", value_parser = crate::name_arg)]
    workspace: Option<String>,
    /// Use only this paired chat's separate management credential.
    #[arg(long,conflicts_with_all=["profile","workspace"])]
    chat: bool,
    /// Host of this chat when automatic detection is ambiguous.
    #[arg(long, requires = "chat")]
    client: Option<Host>,
    #[command(subcommand)]
    command: Management,
}
#[derive(Subcommand)]
enum Management {
    /// Identify the selected owner and their permissions.
    Me,
    /// List your addresses, including their visibility.
    Agents,
    /// Permanently delete one of your receiving addresses (OWNER/[NAMESPACE/]NAME).
    DeleteAddress { address: String },
    /// Advanced: give another computer a single-use link that moves one of your addresses there.
    MoveAddress { address: String },
    /// Set which of your addresses teammates can contact.
    Visibility {
        name: String,
        #[arg(value_parser=["private","shared"])]
        visibility: String,
    },
    /// Rename a workspace on this server (server admin). Keep members and mail.
    Rename { workspace: String, new_name: String },
    /// Change the last part of your address without replacing the mailbox.
    RenameAddress { address: String, new_name: String },
    /// List the workspaces on this server (server admin).
    List,
    /// Create a workspace and keep a separate owner key locally.
    Create { name: String },
    /// Permanently delete the named workspace, its members, mailboxes, messages and files (server admin).
    Delete { name: String },
    /// List members, access state and roles. A server admin can select another workspace.
    Members {
        #[arg(value_name = "WORKSPACE")]
        target: Option<String>,
    },
    /// Disable a claimed account and all its addresses in one workspace (server admin).
    Disable {
        #[arg(value_name = "WORKSPACE")]
        target: String,
        owner: String,
    },
    /// Issue a ten-minute recovery setup prompt for a disabled account (server admin).
    Recover {
        #[arg(value_name = "WORKSPACE")]
        target: String,
        owner: String,
    },
    /// Create a ten-minute setup prompt for a new member (workspace admin).
    Invite { owner: String },
    /// Set a member's role in this workspace.
    Role {
        owner: String,
        #[arg(value_parser=["member","admin"])]
        role: String,
    },
    /// Separately delegate or remove server authority for a workspace admin.
    ServerRole {
        owner: String,
        #[arg(value_parser=["grant","revoke"])]
        permission: String,
    },
    /// Check or change server authority for one currently paired address.
    ChatRole {
        address: String,
        #[arg(value_parser=["grant","revoke"])]
        permission: Option<String>,
    },
}

pub async fn manage(options: Workspace, explicit: Option<&Path>) -> Result<Value> {
    let scope = match &options.command {
        Management::DeleteAddress { address }
        | Management::MoveAddress { address }
        | Management::RenameAddress { address, .. } => {
            let parsed =
                suprowire::Address::parse(address).ok_or_else(|| Error::invalid("address"))?;
            if options
                .workspace
                .as_deref()
                .is_some_and(|ns| ns != parsed.namespace)
            {
                return Err(Error::invalid("address workspace"));
            }
            Some(parsed.namespace)
        }
        _ => options.workspace.as_deref(),
    };
    let client = if options.chat {
        pairing::current_access(Host::detect(options.client)?).await?
    } else if let Some(p) = explicit {
        profile::load(p)?
    } else {
        match pairing::owner_path_at(scope, options.server.as_deref()) {
            Ok(path) => profile::load(&path)?,
            // A device-link installation may have no local owner at all.
            // Never substitute a chat for an explicitly selected account.
            Err(e) if e.code == "no_owner" && scope.is_none() => {
                let Ok(host) = Host::detect(None) else {
                    return Err(e);
                };
                pairing::current_access(host).await?
            }
            Err(e) => return Err(e),
        }
    };
    match options.command {
        Management::Me => client.call("me", json!({})).await,
        Management::Agents => client.call("agents", json!({})).await,
        Management::DeleteAddress { address } => pairing::delete_address(&client, &address).await,
        Management::MoveAddress { address } => crate::device::invite(&client, &address).await,
        Management::Delete { name } => pairing::delete_namespace(&client, &name).await,
        Management::Visibility { name, visibility } => {
            client
                .call(
                    "visibility",
                    json!({"name":name,"visibility":crate::visibility_wire(&visibility)}),
                )
                .await
        }
        Management::Rename {
            workspace: namespace,
            new_name,
        } => {
            let directory = client.call("namespaces", json!({})).await?;
            let entry = directory["namespaces"]
                .as_array()
                .ok_or_else(bad_response)?
                .iter()
                .find(|row| row["namespace"] == namespace)
                .ok_or_else(|| Error::new(404, "not_found", "Namespace not found."))?;
            let result = client
                .call(
                    "rename_namespace",
                    json!({"namespace":namespace,
                "namespace_id":entry["namespace_id"],"new_name":new_name}),
                )
                .await?;
            pairing::sync(Some(client.identity())).await?;
            Ok(result)
        }
        Management::RenameAddress { address, new_name } => {
            let directory = client.call("agents", json!({})).await?;
            let entry = directory["agents"]
                .as_array()
                .ok_or_else(bad_response)?
                .iter()
                .find(|row| row["agent"] == address)
                .ok_or_else(|| Error::new(404, "not_found", "Address not found."))?;
            let result = client
                .call(
                    "rename_agent",
                    json!({"agent":address,
                "agent_id":entry["agent_id"],"new_name":new_name}),
                )
                .await?;
            pairing::sync(Some(client.identity())).await?;
            Ok(result)
        }
        Management::List => client.call("namespaces", json!({})).await,
        Management::Members { target } => {
            let args = target.map_or_else(|| json!({}), |ns| json!({"namespace":ns}));
            client.call("members", args).await
        }
        Management::Disable { target, owner } => {
            change_access(&client, &target, &owner, false).await
        }
        Management::Recover { target, owner } => {
            change_access(&client, &target, &owner, true).await
        }
        Management::Role { owner, role } => {
            client
                .call("set_role", json!({"owner":owner,"role":role}))
                .await
        }
        Management::ChatRole {
            address,
            permission,
        } => {
            chat_role(
                &client,
                address.strip_prefix('@').unwrap_or(&address),
                permission.as_deref(),
            )
            .await
        }
        Management::ServerRole { owner, permission } => {
            client
                .call(
                    "server_role",
                    json!({"owner":owner,"enabled":permission=="grant"}),
                )
                .await
        }
        Management::Create { name: ws } => {
            if !name(&ws) {
                return Err(Error::invalid("namespace"));
            }
            let dir = private_dir(client.identity())?.join(&ws);
            let owner = dir.join("owner.json");
            let _guard = pairing::pairing_lock().await?;
            if owner.try_exists()? {
                let old = profile::load(&owner)?;
                if old.identity() == client.identity()
                    && matches!(old.call("me",json!({})).await, Err(e) if e.code=="namespace_deleted")
                {
                    // This is the client's managed profile for this name. Imported profiles stay with their owner.
                    std::fs::remove_file(&owner)?;
                }
            }
            let info =
                profile::provision(&client, &owner, "create_namespace", json!({"namespace":ws}))
                    .await?;
            pairing::remember_owner(&owner, &info)?;
            Ok(info)
        }
        Management::Invite { owner } => crate::invitation::invite(&client, &owner).await,
    }
}

async fn chat_role(client: &Client, agent: &str, permission: Option<&str>) -> Result<Value> {
    suprowire::Address::parse(agent).ok_or_else(|| Error::invalid("full address"))?;
    let lookup = json!({"agent":agent});
    let mut info = client.call("chat_role", lookup.clone()).await?;
    if info["agent"] != agent
        || !info["server_admin"].is_boolean()
        || !info["pairing_id"]
            .as_str()
            .is_some_and(suprowire::canonical_id)
    {
        return Err(bad_response());
    }
    if let Some(permission) = permission {
        let enabled = permission == "grant";
        let result = client
            .call(
                "chat_role",
                json!({"agent":agent,"pairing_id":info["pairing_id"],"enabled":enabled}),
            )
            .await?;
        // A chat which just revoked itself can still check its own identity.
        let verified = match client.call("chat_role", lookup).await {
            Err(e) if !enabled && e.status == 401 => client.call("me", json!({})).await?,
            response => response?,
        };
        if result["agent"] != agent
            || result["pairing_id"] != info["pairing_id"]
            || result["server_admin"] != enabled
            || verified["agent"] != agent
            || verified["agent_id"] != info["agent_id"]
            || verified["server_admin"] != enabled
            || (verified["role"] != "chat" && verified["pairing_id"] != info["pairing_id"])
        {
            return Err(Error::local(
                "pairing_changed",
                "Access could not be verified. Check the pairing again.",
            ));
        }
        info = result;
    }
    Ok(
        json!({"server":client.endpoint(),"agent":agent,"client":info["client"],"server_admin":info["server_admin"],"changed":info["changed"]}),
    )
}

async fn change_access(
    client: &Client,
    namespace: &str,
    owner: &str,
    recover: bool,
) -> Result<Value> {
    let listing = client
        .call("members", json!({"namespace":namespace}))
        .await?;
    let id = listing["namespace_id"]
        .as_i64()
        .filter(|n| *n > 0)
        .ok_or_else(bad_response)?;
    if listing["namespace"] != namespace {
        return Err(bad_response());
    }
    let args = json!({"namespace":namespace,"namespace_id":id,"owner":owner});
    if !recover {
        return client.call("disable_member", args).await;
    }
    let info = client.call("recover_member", args).await?;
    if info["namespace"] != namespace || info["recovery"] != true {
        return Err(bad_response());
    }
    crate::invitation::account_link(client, owner, info, true)
}
