//! One-use invitations. The server sees a proof only during an authenticated
//! exchange. The new long-lived key is generated and stored by this client.
use crate::{
    client::{Client, bad_response},
    install, onboarding,
    pairing::{self, Destination, Host, Source},
    profile,
};
use clap::Args;
use serde_json::{Value, json};
use std::{io::Read, path::Path};
use suprowire::{Error, Result, fingerprint, member_link, name, token};

pub const GUIDE: &str = concat!(
    "https://github.com/supronivelo/suprowire/blob/v",
    env!("CARGO_PKG_VERSION"),
    "/docs/invitations.md"
);

/// Read the entire fragment from stdin, never from argv or a query parameter.
pub fn read(kind: &str) -> Result<(Client, String)> {
    let invalid = || Error::invalid("SuproWire invitation link");
    let mut line = String::new();
    std::io::stdin()
        .take(2049)
        .read_to_string(&mut line)
        .map_err(|_| invalid())?;
    if line.len() > 2048 {
        return Err(invalid());
    }
    let (url, fragment) = line.trim().split_once("/pair#").ok_or_else(invalid)?;
    let (prefix, rest) = fragment.split_once('/').ok_or_else(invalid)?;
    let (scope, proof) = rest.rsplit_once('/').ok_or_else(invalid)?;
    if prefix != kind || !token(proof) || url.ends_with('/') {
        return Err(invalid());
    }
    Ok((Client::new(url, proof.into())?, scope.into()))
}

pub async fn invite(client: &Client, owner: &str) -> Result<Value> {
    let info = client.call("invite", json!({"owner":owner})).await?;
    let namespace = info["namespace"].as_str().ok_or_else(bad_response)?;
    let proof = info["invitation"].as_str().ok_or_else(bad_response)?;
    if info["owner"] != owner || !info["expires_at"].is_string() {
        return Err(bad_response());
    }
    let link = member_link(&client.url, namespace, owner, proof)?;
    let target = if namespace == suprowire::DEFAULT_NAMESPACE {
        "SuproWire".to_owned()
    } else {
        format!("the SuproWire namespace {namespace}")
    };
    let prompt = format!(
        "Join {target} as {owner} and connect this local project chat. Follow {GUIDE} to install the verified client and plugin. Show my address and connection state.\n{link}"
    );
    Ok(
        json!({"namespace":namespace,"owner":owner,"expires_at":info["expires_at"],"link":link,"prompt":prompt}),
    )
}

pub struct Member {
    client: Client,
    namespace: String,
    owner: String,
}

impl Member {
    pub fn read() -> Result<Self> {
        let (client, scope) = read("join")?;
        let (namespace, owner) = scope
            .split_once('/')
            .filter(|(ns, owner)| name(ns) && name(owner))
            .ok_or_else(|| Error::invalid("membership link"))?;
        Ok(Self {
            client,
            namespace: namespace.into(),
            owner: owner.into(),
        })
    }
    pub async fn enroll(&self, path: &Path) -> Result<Value> {
        profile::provision(
            &self.client,
            path,
            "enroll",
            json!({"namespace":self.namespace,"owner":self.owner}),
        )
        .await
    }

    /// The pairing lock is held and the chosen chat and account name are free.
    pub async fn redeem(&self, host: Host, session: &str, installed: bool) -> Result<()> {
        let request = fingerprint(&json!([
            self.client.token,
            self.namespace,
            self.owner,
            host.key(),
            session
        ]));
        let path = onboarding::private_dir(&self.client.url)?
            .join("members")
            .join(request)
            .join("owner.json");
        // Resume if enrollment succeeded but local plugin installation was interrupted.
        if !path.try_exists()? {
            self.enroll(&path).await?;
        }
        let saved = profile::load(&path)?;
        if saved.url != self.client.url {
            return Err(bad_response());
        }
        let info = saved.call("me", json!({})).await?;
        if info["namespace"] != self.namespace
            || info["owner"] != self.owner
            || !matches!(info["role"].as_str(), Some("member" | "admin"))
        {
            return Err(bad_response());
        }
        if !installed {
            install::install(vec![host]).await?;
        }
        pairing::remember_owner(&path, &info)
    }
}

#[derive(Args)]
pub struct Join {
    #[command(flatten)]
    destination: Destination,
    /// The plugin is already installed on this computer.
    #[arg(long)]
    installed: bool,
}

pub async fn join(mut opts: Join) -> Result<Value> {
    let link = Member::read()?;
    let dest = &mut opts.destination;
    if dest
        .namespace
        .as_deref()
        .is_some_and(|s| s != link.namespace)
        || dest
            .requested()?
            .is_some_and(|a| a.namespace != link.namespace || a.owner != link.owner)
        || dest.replace
    {
        return Err(Error::invalid("invited destination"));
    }
    dest.namespace = Some(link.namespace.clone());
    pairing::connect_from(opts.destination, Source::Member(&link, opts.installed)).await
}
