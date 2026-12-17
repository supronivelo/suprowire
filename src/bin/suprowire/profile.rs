//! Crash-safe enrollment and rotation. An uncertain retry uses exactly the saved key.
use crate::client::{Client, bad_response, origin};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use suprowire::{Address, Error, Result, files, fingerprint, name, new_token, sha256, token};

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
    let mut client = Client::new(
        record["url"].as_str().unwrap(),
        record["token"].as_str().unwrap().into(),
    )?;
    client.address_only = record["scope"] == "addresses";
    Ok(client)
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

/// Creation is a property of the mailbox. Never infer it from its current name or pairing.
pub fn creation_type(info: &Value) -> Option<&str> {
    info["creation_type"]
        .as_str()
        .filter(|kind| matches!(*kind, "manual" | "generated" | "automatic"))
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
        let kind = creation_type(result);
        if action == "register" && (kind.is_none() || kind != creation_type(args)) {
            return Err(bad_response());
        }
        if action == "cloud_workspace"
            && (args["action"] != "sender"
                || result["visibility"] != "private"
                || kind != Some("automatic")
                || !args["to"]
                    .as_str()
                    .and_then(Address::parse)
                    .is_some_and(|target| {
                        target.namespace == ws
                            && result["agent"]
                                .as_str()
                                .and_then(Address::parse)
                                .is_some_and(|agent| agent.owner == target.owner)
                    }))
        {
            return Err(bad_response());
        }
        // Rotation can already have replaced the old credential. An absent
        // creation type must not prevent recovery of the new key.
        let mut info =
            json!({"namespace":ws,"agent":result["agent"],"visibility":result["visibility"]});
        if let Some(kind) = kind {
            info["creation_type"] = json!(kind);
        }
        Ok(info)
    }
}

#[test]
fn rotation_preserves_creation_type_without_requiring_it_for_key_recovery() {
    let args = json!({"name":"qa"});
    let registration = json!({"name":"qa", "creation_type":"manual"});
    let mut reply = json!({"namespace":"dev", "agent":"alice/dev/qa", "visibility":"private"});
    let rotated = confirmed("rotate", &args, &reply).unwrap();
    assert!(rotated.get("creation_type").is_none());
    assert!(confirmed("register", &registration, &reply).is_err());
    reply["creation_type"] = json!("automatic");
    assert_eq!(
        confirmed("rotate", &args, &reply).unwrap()["creation_type"],
        "automatic"
    );
    assert!(confirmed("register", &registration, &reply).is_err());
    reply["agent"] = json!("alice/dev/other");
    assert!(confirmed("rotate", &args, &reply).is_err());
}

pub async fn rotate(
    owner: &Client,
    out: &Path,
    name: &str,
    keep_keys_from: Option<&Path>,
) -> Result<Value> {
    let previous = keep_keys_from.map(load).transpose()?;
    let mut args = json!({"name":name});
    if let Some(old) = &previous {
        if old.identity() != owner.identity() {
            return Err(Error::invalid("agent profile for this server"));
        }
        // Include the guard in the pending request digest before generating a token.
        args["previous_credential"] = json!(sha256(&old.token));
    }
    provision_inner(owner, out, "rotate", args, previous.as_ref()).await
}

struct Rotation {
    address: String,
    snapshot: Option<(tempfile::NamedTempFile, PathBuf)>,
}

async fn prepare_rotation(
    previous: &Client,
    owner: &Client,
    args: &Value,
    retry: bool,
) -> Result<Rotation> {
    let next = Client::new(owner.identity(), args["token"].as_str().unwrap().into())?;
    let mismatch = || {
        Error::local(
            "rotation_profile",
            "Use this agent's active profile and local keys on this device.",
        )
    };
    // After a lost response the old credential no longer authenticates. Only
    // the token from this exact pending request may prove that it committed.
    let (keys, committed) = match previous.raw_call("suprowire_keys", json!({})).await {
        Ok(keys) => (keys, false),
        Err(e) if retry && e.status == 401 => {
            (next.raw_call("suprowire_keys", json!({})).await?, true)
        }
        Err(e) if e.status == 401 => return Err(mismatch()),
        Err(e) => return Err(e),
    };
    let address = keys["agent"].as_str().ok_or_else(bad_response)?;
    let agent = Address::parse(address).ok_or_else(bad_response)?;
    let account = owner.call("me", json!({})).await?;
    if args["name"] != agent.agent
        || account["owner"] != agent.owner
        || account["namespace"] != agent.namespace
        || !matches!(account["role"].as_str(), Some("admin" | "member"))
    {
        return Err(mismatch());
    }
    Ok(Rotation {
        address: address.into(),
        snapshot: crate::encryption::copy_for_rotation(previous, &next, &keys, committed)?,
    })
}

pub async fn provision(client: &Client, path: &Path, action: &str, args: Value) -> Result<Value> {
    provision_inner(client, path, action, args, None).await
}

fn retry(mut error: Error) -> Error {
    error
        .message
        .push_str(" Repeat the same command with the same profile to recover.");
    error
}

async fn provision_inner(
    client: &Client,
    path: &Path,
    action: &str,
    mut args: Value,
    previous: Option<&Client>,
) -> Result<Value> {
    // Do not create a pending credential or copy a vault for an operation
    // that this device's limited address profile cannot perform.
    client.check_scope(action)?;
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
    let rotation = if let Some(old) = previous {
        match prepare_rotation(old, client, &args, !created).await {
            Ok(rotation) => Some(rotation),
            Err(e) if created => {
                // No rotation request has been submitted.
                fs::remove_file(pending)?;
                return Err(e);
            }
            Err(e) => return Err(retry(e)),
        }
    } else {
        None
    };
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
        Err(e) => {
            if created
                && e.code != "bad_response"
                && matches!(e.status, 400 | 401 | 403 | 404 | 409 | 422)
            {
                fs::remove_file(pending)?;
                return Err(e);
            }
            return Err(retry(e));
        }
    };
    if let Some(rotation) = rotation {
        if safe["agent"] != rotation.address {
            return Err(retry(bad_response()));
        }
        if let Some((temp, vault)) = rotation.snapshot {
            files::publish(&temp, &vault).map_err(|e| retry(e.into()))?;
        }
    }
    write(
        &path,
        &json!({"url":client.identity(),"token":record["token"]}),
    )
    .map_err(|e| retry(e.into()))?;
    fs::remove_file(pending)?;
    if matches!(
        action,
        "register" | "rotate" | "redeem_device" | "cloud_workspace"
    ) {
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
