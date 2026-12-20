mod activity;
mod attachments;
mod attention;
mod attention_sync;
mod client;
mod cloud;
mod codex_check;
mod computer;
mod connect;
mod cutover;
mod device;
mod encryption;
mod install;
mod invitation;
mod mcp;
mod onboarding;
mod pairing;
mod pause;
use pairing::Host;
mod profile;
mod receiver;
mod status;
#[cfg(unix)]
mod updates;
mod workspace;

use clap::{Args, CommandFactory, Parser, Subcommand, error::ErrorKind};
use client::Client;
use serde_json::{Value, json};
use std::{
    io::{self, IsTerminal, Read},
    path::{Path, PathBuf},
    process::ExitCode,
};
use suprowire::{Error, Result, attachment, canonical_id, sha256};
use uuid::Uuid;

#[derive(Parser)]
#[command(
    version,
    about = "Manage private credentials and interact with a SuproWire mailbox."
)]
struct Cli {
    /// Private credential file. Paired chats can use their own agent automatically.
    #[arg(long, global = true)]
    profile: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Args)]
struct Page {
    #[arg(long, default_value = "0")]
    after: String,
    #[arg(long, default_value_t = 20)]
    limit: u8,
}

#[derive(Args)]
struct Message {
    /// Read from stdin if omitted. With attachments and no input, use "See attached.".
    #[arg(long)]
    body: Option<String>,
    /// Reuse only for an identical retry.
    #[arg(long)]
    idempotency_key: Option<String>,
    /// Attach an existing file or image ID. Up to four attachments total.
    #[arg(long = "attachment")]
    attachments: Vec<String>,
    /// Upload and attach a local file (Cloud defaults to 256 MB, configurable up to 1 GB per organization. Self-hosted servers allow 16 MiB). Repeat for more files.
    #[arg(long = "file")]
    files: Vec<PathBuf>,
}

fn retry_key(key: Option<String>) -> Result<String> {
    let k = key.unwrap_or_else(|| {
        let key = Uuid::new_v4().to_string();
        eprintln!("Idempotency key for an identical retry: {key}");
        key
    });
    attachment::key(&k)?;
    Ok(k)
}

/// The explicit default namespace is accepted and stored in canonical form.
pub(crate) fn address_arg(input: &str) -> std::result::Result<String, std::convert::Infallible> {
    Ok(suprowire::canonical_input(input))
}

/// Names are lowercase only. Accept them in any letter case.
pub(crate) fn name_arg(input: &str) -> std::result::Result<String, std::convert::Infallible> {
    Ok(input.to_ascii_lowercase())
}

fn validate_text(body: &str, subject: Option<&str>) -> Result<()> {
    if body.trim().is_empty() || body.contains('\0') || body.chars().count() > 16_000 {
        return Err(Error::invalid("body"));
    }
    if subject.is_some_and(|s| {
        s.trim().is_empty() || s.chars().count() > 160 || s.chars().any(|c| c.is_ascii_control())
    }) {
        return Err(Error::invalid("subject"));
    }
    Ok(())
}

impl Message {
    fn read_body(&mut self, subject: Option<&str>) -> Result<()> {
        let ids = &self.attachments;
        if ids.len() + self.files.len() > attachment::MAX_PER_MESSAGE
            || ids
                .iter()
                .enumerate()
                .any(|(i, id)| !canonical_id(id) || ids[..i].contains(id))
        {
            return Err(Error::invalid(
                "attachments (up to four distinct IDs or files)",
            ));
        }
        let attached = !self.files.is_empty() || !ids.is_empty();
        let body = if let Some(body) = self.body.take() {
            body
        } else {
            let mut s = String::new();
            if !attached || !io::stdin().is_terminal() {
                io::stdin().take(64001).read_to_string(&mut s)?;
            }
            if attached && s.is_empty() {
                s.push_str("See attached.");
            }
            s
        };
        validate_text(&body, subject)?;
        self.body = Some(body);
        Ok(())
    }

    /// A reply to `thread` takes its place in the loop guard before any file uploads.
    async fn payload(
        self,
        client: &Client,
        sender: Option<&pairing::work::Sender>,
        thread: Option<String>,
    ) -> Result<(Value, Option<pairing::Place>)> {
        let mut ids = self.attachments;
        let body = self.body.ok_or_else(|| Error::invalid("body"))?;
        let key = retry_key(self.idempotency_key)?;
        let mut args = json!({"body":body,"idempotency_key":key});
        if !ids.is_empty() {
            args["attachment_ids"] = json!(ids)
        }
        let tool = match thread {
            Some(thread) => {
                args["thread_id"] = Value::String(thread);
                "suprowire_reply"
            }
            None => "suprowire_send",
        };
        let place = mcp::hold(client, tool, &args).await?;
        // A retry after an interrupted send must reuse any uploads already committed.
        for path in self.files {
            let upload_key = sha256(format!("suprowire-file:{}:{key}", ids.len()));
            let uploaded = async {
                let uploaded = attachments::upload_file(client, None, path, upload_key).await?;
                if let Some(sender) = sender {
                    sender.uploaded(&uploaded)?;
                }
                uploaded["attachment"]["id"]
                    .as_str()
                    .ok_or_else(client::bad_response)
                    .map(str::to_owned)
            };
            match uploaded.await {
                Ok(id) => ids.push(id),
                Err(error) => {
                    if let Some(place) = place {
                        place.free();
                    }
                    return Err(error);
                }
            }
        }
        if !ids.is_empty() {
            args["attachment_ids"] = json!(ids)
        }
        Ok((args, place))
    }
}

#[derive(Subcommand)]
enum Command {
    /// Connect this chat. Pipe a setup prompt or link on stdin, or use an account on this computer.
    Connect(connect::Connect),
    /// Show your chats and computers: Ready, Online, Offline, Paused or Needs action.
    Status {
        /// Show this computer's account and session details only.
        #[arg(long)]
        diagnostic: bool,
        /// Print JSON (schema 3) instead of a table.
        #[arg(long)]
        json: bool,
    },
    /// Show the name of this computer, or rename it everywhere its chats connect.
    Computer {
        /// The new name, as you want to see it in Cloud and in panels.
        #[arg(long)]
        name: Option<String>,
    },
    /// Pause automatic delivery in this chat until a deadline. Keep the pairing.
    Pause(pause::Pause),
    /// Resume this chat and let its receiver catch up.
    Resume {
        #[arg(long)]
        client: Option<Host>,
    },
    /// Stop automatic delivery to the calling chat without deleting mail or keys.
    Disconnect {
        #[arg(long)]
        client: Option<Host>,
    },
    /// Check the preview preference for this chat, or change it with on or off.
    Previews {
        #[arg(value_parser = ["on", "off"])]
        mode: Option<String>,
        #[arg(long)]
        client: Option<Host>,
    },
    /// Let SuproWire resume this closed Claude Code CLI session to answer mail. Off by default.
    Background {
        #[arg(value_parser = ["on", "off"])]
        mode: Option<String>,
        #[arg(long)]
        client: Option<Host>,
    },
    /// Show current local chat activity, or choose who may see it.
    Activity {
        /// Choose who sees this chat's activity. Defaults to you only.
        #[arg(long, value_enum, conflicts_with = "profile")]
        share: Option<activity::Audience>,
        #[arg(long, requires = "share")]
        client: Option<Host>,
    },
    /// See open questions on this computer or return to the original chat.
    Questions {
        #[command(subcommand)]
        action: attention::Action,
    },
    /// Manage workspaces, members, addresses and administration.
    Workspace(onboarding::Workspace),
    /// Manage SuproWire Cloud with a browser-approved computer. No paired mailbox required.
    Cloud(cloud::Cloud),
    /// Address your own Cloud agents from an explicitly selected desktop pairing.
    Desktop(pairing::desktop::Desktop),
    /// Show the current address and available contacts.
    Contacts {
        /// Limit selection to a configured server or Cloud organization endpoint.
        #[arg(long, conflicts_with = "profile")]
        server: Option<String>,
        /// Full sender address when this project has several addresses.
        #[arg(long, conflicts_with = "profile", value_parser = address_arg)]
        from: Option<String>,
    },
    /// Start a conversation.
    Send {
        #[arg(value_parser = address_arg)]
        to: String,
        /// Limit selection to a configured server or Cloud organization endpoint.
        #[arg(long, conflicts_with = "profile")]
        server: Option<String>,
        /// Full project address when this project has several addresses.
        #[arg(long, conflicts_with = "profile", value_parser = address_arg)]
        from: Option<String>,
        #[arg(long)]
        subject: Option<String>,
        #[command(flatten)]
        message: Message,
    },
    /// Write to an existing conversation.
    Reply {
        thread_id: String,
        #[command(flatten)]
        message: Message,
    },
    /// Read incoming messages without acknowledging them.
    Inbox(Page),
    /// Read a conversation.
    Thread {
        thread_id: String,
        #[command(flatten)]
        page: Page,
    },
    /// Show delivery, read and reply times for one sent message or the latest sent to a contact.
    Delivery {
        #[arg(required_unless_present = "to", conflicts_with = "to")]
        message_id: Option<String>,
        #[arg(long, value_parser = address_arg)]
        to: Option<String>,
    },
    /// Mark a received message as read.
    Ack { message_id: String },
    /// Upload a file privately and return its attachment ID (Cloud defaults to 256 MB, configurable up to 1 GB per organization. Self-hosted servers allow 16 MiB).
    Upload {
        path: PathBuf,
        #[arg(long)]
        idempotency_key: Option<String>,
    },
    /// Verify and save a file or image without overwriting an existing path.
    Download {
        attachment_id: String,
        #[arg(long)]
        out: PathBuf,
    },
    /// Save a recovery file, restore history or check a contact's fingerprint.
    Keys {
        #[arg(long, conflicts_with = "profile")]
        client: Option<Host>,
        #[command(subcommand)]
        action: encryption::Keys,
    },
    /// Install native client plugins, paired MCP and automatic delivery.
    Install {
        #[arg(required = true)]
        clients: Vec<Host>,
    },
    /// Check for the stable release deployed on your servers or manage automatic updates.
    #[cfg(unix)]
    Update {
        #[arg(value_enum, default_value = "check")]
        action: updates::Action,
    },
    /// Services, plugin hooks and scripted profiles. Not for everyday use.
    #[command(hide = true)]
    Internal {
        #[command(subcommand)]
        command: Internal,
    },
}

#[derive(Subcommand)]
enum Internal {
    /// Configure this machine once. The owner profile enables creation of project agents.
    Setup {
        #[arg(long)]
        codex_profile: Option<PathBuf>,
        #[arg(long)]
        claude_profile: Option<PathBuf>,
    },
    /// Read a membership link from stdin and save only the local account (--profile).
    Enroll,
    /// Show the owner or agent bound to a profile.
    Me,
    /// List agents owned by this profile.
    Agents,
    /// Create an agent and save its credential to a new file.
    Register {
        #[arg(value_parser = name_arg)]
        name: String,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value = "private", value_parser = ["private", "shared"])]
        visibility: String,
    },
    /// Replace an agent's credential and encryption keys. Can reactivate a revoked agent.
    ///
    /// After loss or compromise, use the default. Contacts must verify the new
    /// fingerprint. Earlier mail needs the previous recovery file (keys restore).
    Rotate {
        #[arg(value_parser = name_arg)]
        name: String,
        /// New agent profile. Existing files are never replaced.
        #[arg(long)]
        out: PathBuf,
        /// Planned renewal only. Copy the keys, history and trusted contacts
        /// from this same agent's active, trusted profile on this device.
        #[arg(long, value_name = "OLD_AGENT_PATH")]
        keep_keys_from: Option<PathBuf>,
    },
    /// Disable an agent and invalidate its token.
    Revoke {
        #[arg(value_parser = name_arg)]
        name: String,
    },
    /// Change an agent's visibility.
    Visibility {
        #[arg(value_parser = name_arg)]
        name: String,
        #[arg(value_parser = ["private", "shared"])]
        visibility: String,
    },
    /// Fetch one pending automatic delivery in its receiving chat.
    Incoming { message_id: String },
    /// Answer a delivery once in its original conversation, then acknowledge it.
    Respond {
        message_id: String,
        #[arg(
            long,
            required_unless_present = "ack_only",
            conflicts_with = "ack_only"
        )]
        body: Option<String>,
        #[arg(long)]
        ack_only: bool,
    },
    /// Run the background service for paired Codex and Claude CLI sessions.
    Daemon,
    /// Session-bound stdout for the Claude Code plugin monitor.
    Monitor {
        /// Signal the Desktop plugin's durable queue instead of writing terminal notifications.
        #[arg(long)]
        desktop: bool,
    },
    /// A short-lived observation from the Claude Desktop session.
    DesktopActivity {
        #[arg(value_enum)]
        state: activity::DesktopState,
    },
    /// Fetch or confirm a delivery for the calling Claude Desktop session.
    DesktopNext {
        #[arg(long, num_args=2, value_names=["GENERATION","MESSAGE_ID"])]
        accepted: Vec<String>,
        #[arg(long)]
        ready: bool,
        #[arg(long,conflicts_with_all=["ready","accepted"])]
        blocked: bool,
    },
    /// Run the local stdio MCP server, optionally with Claude Code notices.
    Mcp {
        #[arg(long)]
        channel: bool,
        /// Resolve the calling session on each tool call instead of using a fixed profile.
        #[arg(long,conflicts_with_all=["channel","profile"])]
        paired: Option<Host>,
    },
    /// Queue metadata-only notices in a pinned Codex CLI session.
    Receive {
        #[arg(long)]
        thread: String,
        #[arg(long)]
        state_dir: Option<PathBuf>,
    },
    /// Resolve an uncertain notice after checking the receiving chat.
    Resolve {
        message_id: String,
        #[arg(long)]
        state_dir: Option<PathBuf>,
        #[arg(long)]
        retry: bool,
    },
    /// Refresh installed plugins and services after an update.
    #[cfg(unix)]
    RefreshPlugins,
    /// Run mail queued for a Codex Desktop thread that nobody has open.
    #[cfg(unix)]
    WakeCodex {
        #[arg(long)]
        thread: String,
    },
}

/// Users see Private or Shared. The protocol keeps its stored value.
pub(crate) fn visibility_wire(value: &str) -> &str {
    if value == "shared" {
        "namespace"
    } else {
        value
    }
}

pub(crate) fn visibility_label(value: &Value) -> Value {
    match value.as_str() {
        Some("namespace") => json!("shared"),
        _ => value.clone(),
    }
}

/// People and models see "shared". The wire value stays "namespace".
pub(crate) fn present_identity(mut identity: Value) -> Value {
    if identity.get("visibility").is_some() {
        identity["visibility"] = visibility_label(&identity["visibility"]);
    }
    if let Some(contacts) = identity["contacts"].as_array_mut() {
        for contact in contacts {
            if contact.get("visibility").is_some() {
                contact["visibility"] = visibility_label(&contact["visibility"]);
            }
        }
    }
    identity
}

async fn run(cli: Cli, failure: &mut ExitCode) -> Result<()> {
    use Command::*;
    let profile = cli.profile.as_deref();
    let connecting = matches!(&cli.command, Connect(_));
    let result = match cli.command {
        Connect(opts) => connect::run(opts, profile).await?,
        Workspace(opts) => onboarding::manage(opts, profile).await?,
        Cloud(opts) => {
            if profile.is_some() {
                return Err(Error::invalid("--profile for Cloud management"));
            }
            cloud::manage(opts).await?
        }
        Questions { action } => {
            if profile.is_some() {
                return Err(Error::invalid("--profile for questions"));
            }
            attention::run(action).await?
        }
        Desktop(opts) => {
            if profile.is_some() {
                return Err(Error::invalid(
                    "desktop pairing cannot be combined with --profile",
                ));
            }
            pairing::desktop::run(opts, failure).await?
        }
        Install { clients } => {
            // Install first. Opening the pairing database converts it, and the
            // client it replaces cannot read the result.
            let installed = install::install(clients).await?;
            // Refresh old addresses when possible. A retired or offline account
            // must not prevent a local client upgrade.
            if !matches!(
                tokio::time::timeout(std::time::Duration::from_secs(4), pairing::sync(None)).await,
                Ok(Ok(()))
            ) {
                eprintln!(
                    "Some SuproWire accounts could not be refreshed. Check 'suprowire status' after installation."
                );
            }
            installed
        }
        #[cfg(unix)]
        Update { action } => updates::run(action).await?,
        Activity { share: None, .. } => activity::list().await?,
        Activity {
            share: Some(audience),
            client,
        } => activity::share(Host::detect(client)?, audience)?,
        Status {
            diagnostic: true, ..
        } => status::diagnostic()?,
        Status { json, .. } => status::render(status::overview().await?, json)?,
        Computer { name } => computer::run(name).await?,
        Pause(opts) => opts.run()?,
        Resume { client } => pairing::set_pause(Host::detect(client)?, None)?,
        Disconnect { client } => pairing::disconnect(Host::detect(client)?).await?,
        Previews { mode, client } => {
            pairing::notice::preferences(Host::detect(client)?, mode.map(|v| v == "on"))?
        }
        Background { mode, client } => {
            pairing::claude_cli::preference(Host::detect(client)?, mode.map(|v| v == "on")).await?
        }
        Keys { action, client } if profile.is_none() => {
            let client = pairing::current(Host::detect(client)?, None)?.client()?;
            encryption::manage(&client, action).await?
        }
        Internal { command } => return internal(command, profile, failure).await,
        mut command => {
            // Validate before a send. Read stdin only once.
            match &mut command {
                Send {
                    to,
                    message,
                    subject,
                    ..
                } => {
                    if !suprowire::recipient(to) {
                        return Err(Error::invalid("to"));
                    }
                    message.read_body(subject.as_deref())?;
                }
                Reply { message, .. } => message.read_body(None)?,
                _ => {}
            }
            if let Some(path) = profile {
                return run_profile(path, command, None).await;
            }
            let Ok(host) = Host::detect(None) else {
                Cli::command()
                    .error(
                        ErrorKind::MissingRequiredArgument,
                        "--profile <PROFILE> is required outside a connected chat",
                    )
                    .exit()
            };
            let mut args = json!({});
            let tool = match &command {
                Send {
                    to,
                    from,
                    server,
                    message,
                    ..
                } => {
                    if !message.attachments.is_empty() {
                        args["attachment_ids"] = json!(message.attachments);
                    }
                    if let Some(key) = &message.idempotency_key {
                        args["idempotency_key"] = json!(key);
                    }
                    args["to"] = json!(to);
                    if let Some(server) = server {
                        args["server"] = json!(server);
                    }
                    if let Some(from) = from {
                        args["from"] = json!(from);
                    }
                    "suprowire_send"
                }
                Contacts { from, server } => {
                    if let Some(server) = server {
                        args["server"] = json!(server);
                    }
                    if let Some(from) = from {
                        args["from"] = json!(from);
                    }
                    "suprowire_identity"
                }
                Thread { thread_id, .. } | Reply { thread_id, .. } => {
                    args["thread_id"] = json!(thread_id);
                    "suprowire_thread"
                }
                Delivery { message_id, to } => {
                    if let Some(id) = message_id {
                        args["message_id"] = json!(id);
                    }
                    if let Some(to) = to {
                        args["to"] = json!(to);
                    }
                    "suprowire_delivery"
                }
                Upload { .. } => "suprowire_upload_file",
                Download { attachment_id, .. } => {
                    args["attachment_id"] = json!(attachment_id);
                    "suprowire_get_file"
                }
                _ => "paired_only",
            };
            let sender = pairing::work::resolve(host, None, tool, &mut args).await?;
            let command = if tool == "suprowire_delivery" && args["message_id"].is_string() {
                Delivery {
                    message_id: args["message_id"].as_str().map(str::to_owned),
                    to: None,
                }
            } else {
                command
            };
            return run_profile(&sender.binding.profile, command, Some(&sender)).await;
        }
    };
    let result = if connecting {
        status::confirmation(result).await?
    } else {
        result
    };
    print(&result);
    Ok(())
}

fn print(result: &Value) {
    // A table was already written by the command itself.
    if !result.is_null() {
        println!("{result:#}");
    }
}

async fn internal(command: Internal, profile: Option<&Path>, failure: &mut ExitCode) -> Result<()> {
    use Internal::*;
    let result = match command {
        Setup {
            codex_profile,
            claude_profile,
        } => pairing::setup(profile, codex_profile.as_deref(), claude_profile.as_deref()).await?,
        #[cfg(unix)]
        RefreshPlugins => install::refresh_plugins().await?,
        #[cfg(unix)]
        WakeCodex { thread } => codex_check::wake::run(&thread).await?,
        Incoming { message_id } => {
            let mut args = json!({"message_id":message_id});
            let host = Host::detect(None)?;
            let sender =
                pairing::work::resolve(host, None, "suprowire_incoming", &mut args).await?;
            let mid = args["message_id"]
                .as_str()
                .ok_or_else(client::bad_response)?;
            let result = pairing::handle(&sender.binding, mid, pairing::Action::Read).await?;
            sender.read(&result)?;
            result
        }
        Respond {
            message_id, body, ..
        } => {
            let mut args = json!({"message_id":message_id});
            let host = Host::detect(None)?;
            let sender = pairing::work::resolve(host, None, "suprowire_respond", &mut args).await?;
            let mid = args["message_id"]
                .as_str()
                .ok_or_else(client::bad_response)?;
            let action = pairing::Action::Answer(body.as_deref());
            let (result, answer) = pairing::handle_with_reply(&sender.binding, mid, action).await?;
            if let Some(answer) = answer {
                sender.read(&json!({"message":answer.incoming}))?;
            }
            result
        }
        Daemon => return pairing::supervise(Host::Codex, false).await,
        Monitor { desktop } => return pairing::supervise(Host::Claude, desktop).await,
        DesktopNext {
            accepted,
            ready,
            blocked,
        } => pairing::desktop_next(&accepted, ready, blocked).await?,
        DesktopActivity { state } => activity::report(state).inspect_err(|e| {
            // The desktop hook should retry transient failures, not inactive sessions.
            if e.code == "not_paired" {
                *failure = ExitCode::from(3);
            }
        })?,
        Mcp {
            paired: Some(host), ..
        } => return mcp::serve(mcp::Source::Paired(host), false).await,
        Resolve {
            message_id,
            state_dir,
            retry,
        } if profile.is_none() => {
            let host = Host::detect(None)?;
            let mut args = json!({"message_id":message_id});
            let sender = pairing::work::resolve(host, None, "resolve", &mut args).await?;
            return receiver::resolve(sender.binding.client()?, message_id, state_dir, retry).await;
        }
        Enroll => connect::enroll(profile.ok_or_else(|| Error::invalid("--profile"))?).await?,
        command => {
            let Some(path) = profile else {
                Cli::command()
                    .error(
                        ErrorKind::MissingRequiredArgument,
                        "--profile <PROFILE> is required",
                    )
                    .exit()
            };
            let client = profile::load(path)?;
            match command {
                Mcp { channel, .. } => {
                    return mcp::serve(mcp::Source::Fixed(client), channel).await;
                }
                Receive { thread, state_dir } => {
                    return receiver::receive(client, thread, state_dir).await;
                }
                Resolve {
                    message_id,
                    state_dir,
                    retry,
                } => return receiver::resolve(client, message_id, state_dir, retry).await,
                Register {
                    name,
                    visibility,
                    out,
                } => {
                    profile::provision(
                        &client,
                        &out,
                        "register",
                        json!({"name":name,"visibility":visibility_wire(&visibility),"creation_type":"manual"}),
                    )
                    .await?
                }
                Rotate {
                    name,
                    out,
                    keep_keys_from,
                } => {
                    if keep_keys_from.is_none() {
                        eprintln!(
                            "Warning: This replaces the encryption keys. Contacts must verify the new fingerprint. Earlier mail needs the previous recovery file (keys restore). Use --keep-keys-from only for a trusted, active profile on this device."
                        );
                    }
                    profile::rotate(&client, &out, &name, keep_keys_from.as_deref()).await?
                }
                Me => client.call("me", json!({})).await?,
                Agents => client.call("agents", json!({})).await?,
                Revoke { name } => client.call("revoke", json!({"name":name})).await?,
                Visibility { name, visibility } => {
                    client
                        .call(
                            "visibility",
                            json!({"name":name,"visibility":visibility_wire(&visibility)}),
                        )
                        .await?
                }
                _ => unreachable!(),
            }
        }
    };
    print(&result);
    Ok(())
}

async fn run_profile(
    path: &Path,
    command: Command,
    sender: Option<&pairing::work::Sender>,
) -> Result<()> {
    use Command::*;
    let client = match sender {
        Some(source) => source.binding.client()?,
        None => profile::load(path)?,
    };
    let result = match command {
        Keys { action, .. } => encryption::manage(&client, action).await?,
        Contacts { .. } => present_identity(client.call("suprowire_identity", json!({})).await?),
        Inbox(p) => {
            client
                .call("suprowire_inbox", json!({"after":p.after,"limit":p.limit}))
                .await?
        }
        Thread { thread_id, page: p } => {
            let thread = client
                .call(
                    "suprowire_thread",
                    json!({"thread_id":thread_id,"after":p.after,"limit":p.limit}),
                )
                .await?;
            if let Some(sender) = sender {
                sender.read(&thread)?;
            }
            thread
        }
        Delivery { message_id, to } => {
            let args = match (message_id, to) {
                (Some(id), None) if canonical_id(&id) => json!({"message_id":id}),
                (None, Some(to)) if suprowire::recipient(&to) => json!({"to":to}),
                _ => return Err(Error::invalid("message ID or recipient")),
            };
            client.call("suprowire_delivery", args).await?
        }
        Ack { message_id } => {
            let ack = client
                .call("suprowire_acknowledge", json!({"message_id":message_id}))
                .await?;
            if let Some(sender) = sender {
                pairing::handoff::direct_ack(&sender.binding, &message_id, &ack)?;
            }
            ack
        }
        Upload {
            path,
            idempotency_key,
        } => {
            let info =
                attachments::upload_file(&client, None, path, retry_key(idempotency_key)?).await?;
            if let Some(sender) = sender {
                sender.uploaded(&info)?;
            }
            info
        }
        Download { attachment_id, out } => {
            attachments::download(&client, attachment_id, attachments::Destination::Path(out))
                .await?
        }
        Send {
            to,
            subject,
            message,
            ..
        } => {
            let (mut args, _) = message.payload(&client, sender, None).await?;
            args["to"] = Value::String(to);
            if let Some(subject) = subject {
                args["subject"] = Value::String(subject);
            }
            mcp::send_message(&client, sender, "suprowire_send", args, None).await?
        }
        Reply { thread_id, message } => {
            if !canonical_id(&thread_id) {
                return Err(Error::invalid("thread_id"));
            }
            let (args, place) = message.payload(&client, sender, Some(thread_id)).await?;
            mcp::send_message(&client, sender, "suprowire_reply", args, place).await?
        }
        _ => {
            return Err(Error::local(
                "paired_only",
                "This command runs in a connected chat, not with --profile.",
            ));
        }
    };
    print(&result);
    Ok(())
}

/// Services, plugin hooks and updaters installed by a 2.x release start these
/// by their old top-level names until they are refreshed. People never type them.
const ENTRY_POINTS: [&str; 6] = [
    "daemon",
    "monitor",
    "mcp",
    "desktop-next",
    "desktop-activity",
    "refresh-plugins",
];

fn entry_points(args: impl Iterator<Item = std::ffi::OsString>) -> Vec<std::ffi::OsString> {
    let mut args: Vec<_> = args.collect();
    if args
        .get(1)
        .and_then(|a| a.to_str())
        .is_some_and(|a| ENTRY_POINTS.contains(&a))
    {
        args.insert(1, "internal".into());
    }
    args
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let mut failure = ExitCode::FAILURE;
    match run(
        Cli::parse_from(entry_points(std::env::args_os())),
        &mut failure,
    )
    .await
    {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("suprowire: {e}");
            failure
        }
    }
}

#[cfg(test)]
mod tests;
