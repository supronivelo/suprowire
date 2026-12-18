//! Move one mailbox to this chat. The link proves a single redemption; the device creates its own key.
use crate::{
    client::{Client, bad_response},
    install, invitation, onboarding,
    pairing::{self, Destination, Host, Source},
    profile,
};
use serde_json::{Value, json};
use std::path::PathBuf;
use suprowire::{Address, Error, Result, fingerprint, name, token};

pub struct Link {
    pub client: Client,
    pub namespace: String,
    pub agent: String,
}

impl Link {
    pub async fn redeem(&self, host: Host, session: &str, prior: Option<&str>) -> Result<PathBuf> {
        let args = json!({"namespace":self.namespace,"agent":self.agent});
        // A crash or a lost response can resume only in the same local chat.
        let request = fingerprint(&json!([self.client.token, args, host.key(), session]));
        let path = onboarding::private_dir(self.client.identity())?
            .join("devices")
            .join(format!("{request}.json"));
        if path.try_exists()? {
            let original = path.canonicalize()?;
            if prior.is_some_and(|s| std::path::Path::new(s) == original) {
                return Err(Error::local(
                    "invalid_invitation",
                    "This device link was already used. Check SuproWire status for the current pairing.",
                ));
            }
        } else {
            // Validate before writing a plugin or restarting delivery. Redemption
            // rechecks the invitation transactionally after installation.
            if !path.with_extension("json.pending").try_exists()? {
                let info = self.client.call("check_device", args.clone()).await?;
                if info != args {
                    return Err(bad_response());
                }
                install::install(vec![host]).await?;
            }
            profile::provision(&self.client, &path, "redeem_device", args).await?;
        }
        let saved = profile::load(&path)?;
        if saved.identity() != self.client.identity() {
            return Err(bad_response());
        }
        Ok(path)
    }
}

pub async fn invite(client: &Client, agent: &str) -> Result<Value> {
    let address = Address::parse(agent).ok_or_else(|| Error::invalid("address"))?;
    let info = client.call("invite_device", json!({"agent":agent})).await?;
    let namespace = info["namespace"]
        .as_str()
        .filter(|s| name(s))
        .ok_or_else(bad_response)?;
    let proof = info["invitation"]
        .as_str()
        .filter(|s| token(s))
        .ok_or_else(bad_response)?;
    if namespace != address.namespace || info["agent"] != agent || !info["expires_at"].is_string() {
        return Err(bad_response());
    }
    let link = format!("{}/pair#v2/{agent}/{proof}", client.endpoint());
    let setup = invitation::SETUP;
    let prompt = format!(
        "Move my SuproWire address {agent} to this chat. {setup} Show the state.\n{link}"
    );
    Ok(
        json!({"namespace":namespace,"agent":agent,"expires_at":info["expires_at"],"link":link,"prompt":prompt}),
    )
}

/// Move an existing address to this chat. The link proves a single redemption.
pub async fn pair(link: invitation::Link, host: Host) -> Result<Value> {
    let namespace = Address::parse(&link.scope)
        .ok_or_else(|| Error::invalid("address in the link"))?
        .namespace
        .to_owned();
    let link = Link {
        client: link.client,
        namespace,
        agent: link.scope,
    };
    let dest = Destination {
        client: Some(host),
        workspace: Some(link.namespace.clone()),
        ..Default::default()
    };
    pairing::connect_from(dest, Source::Device(&link)).await
}
