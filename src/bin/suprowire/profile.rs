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
        Some(record["token"].as_str().unwrap().into()),
    )
}

fn write(path: &Path, record: &Value) -> io::Result<()> {
    let mut temp = tempfile::Builder::new()
        .prefix(".suprowire-")
        .tempfile_in(files::parent(path))?;
    writeln!(temp, "{record}")?;
    files::publish(&temp, path)
}

fn confirmed(action: &str, args: &Value, result: &Value) -> Result<Value> {
    let ws = result["workspace"]
        .as_str()
        .filter(|s| name(s))
        .ok_or_else(bad_response)?;
    if action == "redeem_device" {
        if args["workspace"] != ws || result["agent"] != args["agent"] || result["role"] != "agent"
        {
            return Err(bad_response());
        }
        Ok(json!({"workspace":ws,"agent":result["agent"],"role":"agent"}))
    } else if matches!(action, "enroll" | "claim" | "create_workspace") {
        if action != "enroll"
            && (args["workspace"] != ws
                || result["role"] != "admin"
                || (action == "claim"
                    && (result["owner"] != args["owner"] || result["server_admin"] != true)))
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
        let mut info = json!({"workspace":ws,"owner":result["owner"],"role":result["role"]});
        if let Some(id) = result["workspace_id"].as_i64() {
            info["workspace_id"] = json!(id);
        }
        Ok(info)
    } else {
        if !result["agent"]
            .as_str()
            .and_then(|s| s.split_once('/'))
            .is_some_and(|(o, n)| name(o) && name(n) && args["name"] == n)
            || !matches!(result["visibility"].as_str(), Some("private" | "workspace"))
        {
            return Err(Error::local(
                "bad_response",
                "SuproWire did not confirm the agent.",
            ));
        }
        Ok(json!({"workspace":ws,"agent":result["agent"],"visibility":result["visibility"]}))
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
    let hash = fingerprint(&json!([client.url, client.token, action, args]));
    let mut pending = path.as_os_str().to_owned();
    pending.push(".pending");
    let pending = PathBuf::from(pending);
    let mut record = json!({"url":client.url,"token":new_token()?,"pending":hash});
    let created = match write(&pending, &record) {
        Ok(()) => true,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            record = read(&pending)?;
            if record["pending"] != hash || record["url"] != client.url {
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
        && action == "redeem_device"
        && matches!(&response, Err(e) if e.code == "invalid_invitation")
    {
        let local = Client::new(&client.url, Some(record["token"].as_str().unwrap().into()))?;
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
    write(&path, &json!({"url":client.url,"token":record["token"]}))?;
    fs::remove_file(pending)?;
    Ok(safe)
}
