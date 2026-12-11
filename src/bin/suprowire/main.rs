mod attachments;
mod client;
mod mcp;
mod profile;
mod receiver;

use clap::{Args, CommandFactory, Parser, Subcommand, error::ErrorKind};
use client::Client;
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, IsTerminal, Read},
    path::{Path, PathBuf},
    process::ExitCode,
};
use suprowire::{Error, Result, attachment, canonical_id, sha256, token};
use uuid::Uuid;

#[derive(Parser)]
#[command(
    version,
    about = "Manage private credentials and interact with a SuproWire mailbox."
)]
struct Cli {
    /// Required private credential file (new owner profile for enroll).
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
    /// Upload and attach a local file (up to 16 MiB). Repeat for more files.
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

impl Message {
    async fn payload(self, client: &Client) -> Result<Value> {
        let mut ids = self.attachments;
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
        let body = if let Some(body) = self.body {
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
        if body.trim().is_empty() || body.contains('\0') || body.chars().count() > 16_000 {
            return Err(Error::invalid("body"));
        }
        let key = retry_key(self.idempotency_key)?;
        // A retry after an interrupted send must reuse any uploads already committed.
        for path in self.files {
            let upload_key = sha256(format!("suprowire-file:{}:{key}", ids.len()));
            let uploaded = attachments::upload_file(client, None, path, upload_key).await?;
            ids.push(
                uploaded["attachment"]["id"]
                    .as_str()
                    .ok_or_else(client::bad_response)?
                    .to_owned(),
            );
        }
        let mut args = json!({"body":body,"idempotency_key":key});
        if !ids.is_empty() {
            args["attachment_ids"] = json!(ids)
        }
        Ok(args)
    }
}

#[derive(Subcommand)]
enum Command {
    /// Claim an invitation and create an owner profile.
    Enroll {
        #[arg(long)]
        url: String,
        #[arg(long)]
        invitation_stdin: bool,
    },
    /// Show the owner or agent bound to a profile.
    Me,
    /// Invite a new owner to your workspace (admin).
    Invite {
        owner: String,
        #[arg(long)]
        plain: bool,
    },
    /// List agents owned by this profile.
    Agents,
    /// Create an agent and save its credential to a new file.
    Register {
        name: String,
        #[arg(long)]
        out: PathBuf,
        #[arg(long,default_value="private",value_parser=["private","workspace"])]
        visibility: String,
    },
    /// Replace the key and reactivate a revoked agent.
    Rotate {
        name: String,
        #[arg(long)]
        out: PathBuf,
    },
    /// Disable an agent and invalidate its token.
    Revoke { name: String },
    /// Change an agent's visibility.
    Visibility {
        name: String,
        #[arg(value_parser=["private","workspace"])]
        visibility: String,
    },
    /// Show the current agent and available contacts.
    Contacts,
    /// Read incoming messages without acknowledging them.
    Inbox(Page),
    /// Read a conversation.
    Thread {
        thread_id: String,
        #[command(flatten)]
        page: Page,
    },
    /// Mark a received message as read.
    Ack { message_id: String },
    /// Upload a file privately and return its attachment ID (up to 16 MiB).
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
    /// Start a conversation.
    Send {
        to: String,
        #[arg(long)]
        subject: String,
        #[command(flatten)]
        message: Message,
    },
    /// Write to an existing conversation.
    Reply {
        thread_id: String,
        #[command(flatten)]
        message: Message,
    },
    /// Run the local stdio MCP server, optionally with Claude Code notices.
    Mcp {
        #[arg(long)]
        channel: bool,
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
}

fn invitation(stdin: bool) -> Result<String> {
    let line = if stdin {
        let mut line = String::new();
        io::stdin().lock().take(256).read_line(&mut line)?;
        line
    } else {
        rpassword::prompt_password("Invitation: ").map_err(|_| {
            Error::local(
                "input",
                "Use a terminal or pipe an invitation using --invitation-stdin.",
            )
        })?
    };
    if !token(line.trim()) {
        return Err(Error::local(
            "invalid_invitation",
            "Expected one invitation key.",
        ));
    }
    Ok(line.trim().into())
}

async fn run(path: &Path, command: Command) -> Result<()> {
    use Command::*;
    let plain = matches!(command, Invite { plain: true, .. });
    let result = if let Enroll {
        url,
        invitation_stdin,
    } = command
    {
        let client = Client::new(&url, None)?;
        profile::provision(
            &client,
            path,
            "enroll",
            json!({"invitation":invitation(invitation_stdin)?}),
        )
        .await?
    } else {
        let client = profile::load(path)?;
        match command {
            Enroll { .. } => unreachable!(),
            Mcp { channel } => return mcp::serve(client, channel).await,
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
                    json!({"name":name,"visibility":visibility}),
                )
                .await?
            }
            Rotate { name, out } => {
                profile::provision(&client, &out, "rotate", json!({"name":name})).await?
            }
            Me => client.call("me", json!({})).await?,
            Agents => client.call("agents", json!({})).await?,
            Invite { owner, .. } => client.call("invite", json!({"owner":owner})).await?,
            Revoke { name } => client.call("revoke", json!({"name":name})).await?,
            Visibility { name, visibility } => {
                client
                    .call("visibility", json!({"name":name,"visibility":visibility}))
                    .await?
            }
            Contacts => client.call("suprowire_identity", json!({})).await?,
            Inbox(p) => {
                client
                    .call("suprowire_inbox", json!({"after":p.after,"limit":p.limit}))
                    .await?
            }
            Thread { thread_id, page: p } => {
                client
                    .call(
                        "suprowire_thread",
                        json!({"thread_id":thread_id,"after":p.after,"limit":p.limit}),
                    )
                    .await?
            }
            Ack { message_id } => {
                client
                    .call("suprowire_acknowledge", json!({"message_id":message_id}))
                    .await?
            }
            Upload {
                path,
                idempotency_key,
            } => attachments::upload_file(&client, None, path, retry_key(idempotency_key)?).await?,
            Download { attachment_id, out } => {
                attachments::download(&client, attachment_id, attachments::Destination::Path(out))
                    .await?
            }
            Send {
                to,
                subject,
                message,
            } => {
                if !suprowire::address(&to) {
                    return Err(Error::invalid("to"));
                }
                if subject.trim().is_empty()
                    || subject.chars().count() > 160
                    || subject.chars().any(|c| c.is_ascii_control())
                {
                    return Err(Error::invalid("subject"));
                }
                let mut args = message.payload(&client).await?;
                args["to"] = Value::String(to);
                args["subject"] = Value::String(subject);
                client.call("suprowire_send", args).await?
            }
            Reply { thread_id, message } => {
                if !canonical_id(&thread_id) {
                    return Err(Error::invalid("thread_id"));
                }
                let mut args = message.payload(&client).await?;
                args["thread_id"] = Value::String(thread_id);
                client.call("suprowire_reply", args).await?
            }
        }
    };
    if plain {
        let raw = result["invitation"]
            .as_str()
            .filter(|s| token(s))
            .ok_or_else(client::bad_response)?;
        println!("{raw}");
    } else {
        println!("{result:#}");
    }
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let path = cli.profile.unwrap_or_else(|| {
        Cli::command()
            .error(
                ErrorKind::MissingRequiredArgument,
                "--profile <PROFILE> is required",
            )
            .exit()
    });
    match run(&path, cli.command).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("suprowire: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests;
