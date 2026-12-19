//! This computer's ID and the name that its owner sees in Cloud and panels.
//! The first use creates both. The name starts as the system's name.
use crate::{pairing, profile, receiver};
use futures_util::future::join_all;
use serde_json::{Value, json};
use std::{fs, io::Write, path::Path, time::Duration};
use suprowire::{Error, Result, computer};
use tokio::time::timeout;

const FILE: &str = "computer.json";

#[derive(Clone, Debug, PartialEq)]
pub struct Computer {
    pub id: String,
    pub name: String,
}

impl Computer {
    /// The header value that names this computer to a server.
    pub fn header(&self) -> String {
        computer::header(&self.id, &self.name)
    }
}

/// This computer. The first call creates its ID and takes its name from the system.
pub fn local() -> Result<Computer> {
    let path = receiver::state_dir(None)?.join(FILE);
    if let Some(found) = read(&path)? {
        return Ok(found);
    }
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| Error::local("random", "No system randomness."))?;
    let created = Computer {
        id: bytes.iter().map(|b| format!("{b:02x}")).collect(),
        name: computer::name(&system_name()).unwrap_or_else(|| "Computer".into()),
    };
    // Another process may create the file at the same moment. Keep its ID.
    let file = write(&path, &created)?;
    match suprowire::files::publish(&file, &path) {
        Ok(()) => Ok(created),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => read(&path)?.ok_or_else(invalid),
        Err(e) => Err(e.into()),
    }
}

fn invalid() -> Error {
    Error::local(
        "computer",
        "The computer file is damaged. Remove computer.json from the SuproWire state directory.",
    )
}

fn read(path: &Path) -> Result<Option<Computer>> {
    if !path.exists() && !path.is_symlink() {
        return Ok(None);
    }
    let mut text = String::new();
    std::io::Read::read_to_string(&mut suprowire::files::open(path, false)?, &mut text)?;
    let value: Value = serde_json::from_str(&text).map_err(|_| invalid())?;
    let id = value["id"].as_str().filter(|id| computer::id(id));
    let name = value["name"].as_str().and_then(computer::name);
    match (id, name) {
        (Some(id), Some(name)) => Ok(Some(Computer {
            id: id.into(),
            name,
        })),
        _ => Err(invalid()),
    }
}

fn write(path: &Path, computer: &Computer) -> Result<tempfile::NamedTempFile> {
    let mut file = tempfile::Builder::new()
        .prefix(".computer")
        .tempfile_in(suprowire::files::parent(path))?;
    file.write_all(
        json!({"id":computer.id,"name":computer.name})
            .to_string()
            .as_bytes(),
    )?;
    file.as_file().sync_all()?;
    Ok(file)
}

/// The name people gave this computer, with any domain removed.
fn system_name() -> String {
    #[cfg(target_os = "macos")]
    if let Ok(output) = std::process::Command::new("/usr/sbin/scutil")
        .args(["--get", "ComputerName"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        && output.status.success()
        && let Ok(name) = String::from_utf8(output.stdout)
        && !name.trim().is_empty()
    {
        return name;
    }
    #[cfg(unix)]
    {
        let host = rustix::system::uname()
            .nodename()
            .to_string_lossy()
            .into_owned();
        host.split('.').next().unwrap_or_default().to_owned()
    }
    #[cfg(not(unix))]
    std::env::var("COMPUTERNAME").unwrap_or_default()
}

/// Show this computer, or rename it here and on every account it uses.
pub async fn run(name: Option<String>) -> Result<Value> {
    let mut this = local()?;
    let Some(name) = name else {
        return Ok(json!({"computer":{"id":this.id,"name":this.name}}));
    };
    this.name = computer::name(&name).ok_or_else(|| Error::invalid("name"))?;
    let path = receiver::state_dir(None)?.join(FILE);
    write(&path, &this)?
        .persist(&path)
        .map_err(|e| Error::from(e.error))?;
    if let Ok(dir) = fs::File::open(suprowire::files::parent(&path)) {
        let _ = dir.sync_all();
    }
    // Each account keeps its own copy of the name for its owner.
    let local = pairing::status()?;
    let accounts: Vec<_> = local["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|account| account["has_owner_profile"] == true)
        .cloned()
        .collect();
    let renamed = join_all(
        accounts
            .iter()
            .map(|account| timeout(Duration::from_secs(10), rename(account, &this))),
    )
    .await;
    let mut failed = vec![];
    for (account, result) in accounts.iter().zip(renamed) {
        if !matches!(result, Ok(Ok(_))) {
            failed.push(json!({"server":crate::cutover::endpoint(account["server"].as_str().unwrap_or_default()),
                "namespace":account["namespace"]}));
        }
    }
    let mut result =
        json!({"computer":{"id":this.id,"name":this.name},"renamed":accounts.len()-failed.len()});
    if !failed.is_empty() {
        result["failed"] = json!(failed);
    }
    Ok(result)
}

async fn rename(account: &Value, this: &Computer) -> Result<Value> {
    let ns = account["namespace"]
        .as_str()
        .ok_or_else(|| Error::invalid("namespace"))?;
    let owner = profile::load(&pairing::owner_path_for(
        Some(ns),
        account["server"].as_str(),
    )?)?;
    owner
        .call("rename_computer", json!({"id":this.id,"name":this.name}))
        .await
}
