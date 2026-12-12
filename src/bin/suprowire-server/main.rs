mod accounts;
mod administration;
mod chat_access;
mod devices;
mod http;
mod mailbox;
mod protocol;
mod schema;
mod storage;
use rusqlite as db;

use accounts::Mode;
use clap::{Parser, Subcommand};
use rusqlite::TransactionBehavior;
use std::{
    env,
    path::{Path, PathBuf},
    process::ExitCode,
};
use suprowire::{Error, Result};

#[derive(Parser)]
#[command(
    name = "suprowire-server",
    version,
    about = "Run SuproWire or manage local namespaces."
)]
struct Cli {
    /// SQLite database path (default data/suprowire.sqlite3).
    #[arg(long, env = "SUPROWIRE_DB", global = true)]
    db: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Serve HTTP. Use a TLS proxy for remote access.
    Serve {
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long, default_value_t = 8787)]
        port: u16,
    },
    /// On an empty server, issue a single-use installation proof valid for 15 minutes.
    FirstKey,
    /// Grant server administration to an existing local namespace administrator.
    GrantAdmin { namespace: String, owner: String },
    /// Create a namespace and print the first administrator invitation.
    Bootstrap {
        namespace: String,
        owner: String,
        /// Client-facing HTTPS origin (loopback HTTP for local use).
        #[arg(long, value_parser = suprowire::origin)]
        url: String,
    },
    /// Revoke owner and agent keys, then print a new owner invitation.
    Recover {
        namespace: String,
        owner: String,
        /// Client-facing HTTPS origin (loopback HTTP for local use).
        #[arg(long, value_parser = suprowire::origin)]
        url: String,
    },
    /// Disable an owner, pending invitations and all their agents.
    Disable { namespace: String, owner: String },
    /// Write a verified snapshot to a new file.
    Backup {
        #[arg(long)]
        out: PathBuf,
    },
}

fn run(cli: Cli) -> Result<()> {
    let path = match cli.db {
        Some(p) => p,
        None if env::var_os("AGENT_RELAY_DB").is_some_and(|v| !v.is_empty())
            || Path::new("data/relay.sqlite3").exists() =>
        {
            return Err(Error::local(
                "upgrade",
                "Found a 0.1.0 database setting. Select the database with SUPROWIRE_DB or --db.",
            ));
        }
        None => "data/suprowire.sqlite3".into(),
    };
    let mut db = storage::initialize(
        &path,
        matches!(
            cli.command,
            Command::Serve { .. } | Command::Bootstrap { .. } | Command::FirstKey
        ),
    )?;
    match cli.command {
        Command::Serve { host, port } => tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?
            .block_on(http::serve(storage::Store::new(path, db), host, port)),
        Command::Backup { out } => storage::backup(&db, &out),
        command => {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let invitation = match command {
                Command::FirstKey => {
                    let key = administration::first_key(&tx)?;
                    tx.commit()?;
                    println!("{key}");
                    return Ok(());
                }
                Command::GrantAdmin { namespace, owner } => {
                    if tx.execute(
                        "INSERT OR IGNORE INTO server_admins SELECT namespace,owner FROM owners
                        WHERE namespace=? AND owner=? AND role='admin' AND token_hash IS NOT NULL",
                        [&namespace, &owner],
                    )? == 0
                        && !administration::server_admin(&tx, &namespace, &owner)?
                    {
                        return Err(Error::invalid("active namespace administrator"));
                    }
                    None
                }
                Command::Bootstrap {
                    namespace,
                    owner,
                    url,
                } => {
                    let first = !tx.prepare("SELECT 1 FROM owners LIMIT 1")?.exists([])?;
                    let result = accounts::invite(&tx, &namespace, &owner, Mode::Bootstrap)?;
                    if first {
                        tx.execute("INSERT INTO server_admins VALUES(?,?)", [namespace, owner])?;
                    }
                    Some((url, result))
                }
                Command::Recover {
                    namespace,
                    owner,
                    url,
                } => Some((
                    url,
                    accounts::invite(&tx, &namespace, &owner, Mode::Recover)?,
                )),
                Command::Disable { namespace, owner } => {
                    accounts::disable(&tx, &namespace, &owner)?;
                    None
                }
                _ => unreachable!(),
            };
            let link = invitation
                .map(|(url, data)| {
                    suprowire::member_link(
                        &url,
                        data["namespace"].as_str().unwrap(),
                        data["owner"].as_str().unwrap(),
                        data["invitation"].as_str().unwrap(),
                        data["recovery"] == true,
                    )
                })
                .transpose()?;
            tx.commit()?;
            if let Some(link) = link {
                println!("{link}");
            }
            Ok(())
        }
    }
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("suprowire-server: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests;
