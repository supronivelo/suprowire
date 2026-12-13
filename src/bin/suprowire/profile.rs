//! Crash-safe enrollment and rotation. An uncertain retry uses exactly the saved key.
use crate::client::{Client, bad_response, origin};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use suprowire::{Error, Result, files, fingerprint, name, new_token, token};

pub fn expand(path: &Path) -> PathBuf {
    if let Ok(tail) = path.strip_prefix("~")
        && let Some(home) = std::env::home_dir()
    {
        return home.join(tail);
    }
    path.to_owned()
}

fn read(path: &Path) -> Result<Value> {
    let file = files::open(path, false)?;
    let mut bytes = Vec::new();
    file.take(8193).read_to_end(&mut bytes)?;
    let invalid = || Error::local("invalid_profile", "Cannot read a valid private profile.");
    if bytes.len() > 8192 {
        return Err(invalid());
    }
    let mut record: Value = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    if !record["token"].as_str().is_some_and(token) {
        return Err(invalid());
    }
    record["url"] = Value::String(origin(record["url"].as_str().ok_or_else(invalid)?)?);
    Ok(record)
}

pub fn load(path: &Path) -> Result<Client> {
    let record = read(&expand(path))?;
    if record.get("pending").is_some() {
        return Err(Error::local(
            "pending",
            "Finish creating the profile before using it.",
        ));
    }
    Client::new(
        record["url"].as_str().unwrap(),
        record["token"].as_str().unwrap().into(),
    )
}

fn write(path: &Path, record: &Value) -> io::Result<()> {
    let mut temp = tempfile::Builder::new()
        .prefix(".suprowire-")
        .tempfile_in(files::parent(path))?;
    writeln!(temp, "{record}")?;
    files::publish(&temp, path)
}

/// A pairing key is independent of every owner, agent and other chat.
pub fn pairing_key(path: &Path, url: &str) -> Result<Client> {
    if !path.try_exists()? {
        files::mkdir(files::parent(path))?;
        match write(path, &json!({"url":url,"token":new_token()?})) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
    }
    let saved = load(path)?;
    if saved.identity() != url {
        return Err(Error::invalid("chat server"));
    }
    Ok(saved)
}

fn confirmed(action: &str, args: &Value, result: &Value) -> Result<Value> {
    let ws = result["namespace"]
        .as_str()
        .filter(|s| name(s))
        .ok_or_else(bad_response)?;
    if action == "redeem_device" {
        if args["namespace"] != ws || result["agent"] != args["agent"] || result["role"] != "agent"
        {
            return Err(bad_response());
        }
        Ok(json!({"namespace":ws,"agent":result["agent"],"role":"agent"}))
    } else if matches!(action, "enroll" | "restore" | "claim" | "create_namespace") {
        if args["namespace"] != ws
            || (action != "create_namespace" && args["owner"] != result["owner"])
            || (matches!(action, "claim" | "create_namespace") && result["role"] != "admin")
            || (action == "claim" && result["server_admin"] != true)
        {
            return Err(bad_response());
        }
        if !result["owner"].as_str().is_some_and(name)
            || !matches!(result["role"].as_str(), Some("admin" | "member"))
        {
            return Err(Error::local(
                "bad_response",
                "SuproWire did not confirm the owner.",
            ));
        }
        let mut info = json!({"namespace":ws,"owner":result["owner"],"role":result["role"]});
        if let Some(id) = result["namespace_id"].as_i64() {
            info["namespace_id"] = json!(id);
        }
        Ok(info)
    } else {
        if !result["agent"]
            .as_str()
            .and_then(suprowire::Address::parse)
            .is_some_and(|a| a.namespace == ws && args["name"] == a.agent)
            || !matches!(result["visibility"].as_str(), Some("private" | "namespace"))
        {
            return Err(Error::local(
                "bad_response",
                "SuproWire did not confirm the agent.",
            ));
        }
        Ok(json!({"namespace":ws,"agent":result["agent"],"visibility":result["visibility"]}))
    }
}

pub async fn provision(
    client: &Client,
    path: &Path,
    action: &str,
    mut args: Value,
) -> Result<Value> {
    let path = expand(path);
    if path.as_os_str().to_string_lossy().ends_with(".pending") || path.symlink_metadata().is_ok() {
        return Err(Error::local(
            "profile_exists",
            "Choose a new profile path without .pending suffix.",
        ));
    }
    let dir = files::parent(&path);
    files::mkdir(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if dir.metadata()?.mode() & 0o022 != 0 {
            return Err(Error::local(
                "unsafe_directory",
                "Choose a directory only you can write to.",
            ));
        }
    }
    let hash = fingerprint(&json!([client.identity(), client.token, action, args]));
    let mut pending = path.as_os_str().to_owned();
    pending.push(".pending");
    let pending = PathBuf::from(pending);
    let mut record = json!({"url":client.identity(),"token":new_token()?,"pending":hash});
    let created = match write(&pending, &record) {
        Ok(()) => true,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            record = read(&pending)?;
            if record["pending"] != hash || record["url"] != client.identity() {
                return Err(Error::local(
                    "pending",
                    "A different request is pending at this path.",
                ));
            }
            false
        }
        Err(e) => return Err(e.into()),
    };
    args["token"] = record["token"].clone();
    let response = client.call(action, args.clone()).await;
    // A previous attempt may have committed before its response reached this device.
    // Only the private key written before that attempt can prove it succeeded.
    let response = if !created
        && matches!(action, "redeem_device" | "enroll" | "restore")
        && matches!(&response, Err(e) if e.code == "invalid_invitation")
    {
        let local = Client::new(client.identity(), record["token"].as_str().unwrap().into())?;
        match local.call("me", json!({})).await {
            Err(e) if e.status == 401 => response,
            proof => proof,
        }
    } else {
        response
    };
    let result = response.and_then(|v| confirmed(action, &args, &v));
    let safe = match result {
        Ok(v) => v,
        Err(mut e) => {
            if created
                && e.code != "bad_response"
                && matches!(e.status, 400 | 401 | 403 | 404 | 409 | 422)
            {
                fs::remove_file(pending)?;
            } else {
                e.message
                    .push_str(" Repeat the same command with the same profile to recover.");
            }
            return Err(e);
        }
    };
    write(
        &path,
        &json!({"url":client.identity(),"token":record["token"]}),
    )?;
    fs::remove_file(pending)?;
    if matches!(action, "register" | "rotate" | "redeem_device") {
        // The credential has already committed. A failed key announcement
        // must not repeat enrollment. The receiver announces it again.
        if crate::encryption::publish(&load(&path)?).await.is_err() {
            eprintln!(
                "Encryption setup is pending. Start the updated receiver or run 'suprowire contacts' with this profile."
            );
        }
    }
    Ok(safe)
}
