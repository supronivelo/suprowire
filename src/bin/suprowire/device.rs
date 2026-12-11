//! Move one mailbox to this chat. The link proves a single redemption; the device creates its own key.
use crate::{
    client::{Client, bad_response, origin},
    install, onboarding,
    pairing::{self, Destination, Host, Source},
    profile,
};
use clap::Args;
use serde_json::{Value, json};
use std::{io::Read, path::PathBuf, time::Duration};
use suprowire::{Address, Error, Result, fingerprint, name, token};

pub struct Link {
    pub client: Client,
    pub namespace: String,
    pub agent: String,
}

impl Link {
    fn parse(input: &str) -> Result<Self> {
        let invalid = || Error::invalid("SuproWire device link");
        let (url, scope) = input.trim().split_once("/pair#v2/").ok_or_else(invalid)?;
        let (agent, proof) = scope.rsplit_once('/').ok_or_else(invalid)?;
        let address = Address::parse(agent).ok_or_else(invalid)?;
        if !token(proof) || url.ends_with('/') {
            return Err(invalid());
        }
        Ok(Self {
            client: Client::new(&origin(url)?, Some(proof.into()))?,
            namespace: address.namespace.into(),
            agent: agent.into(),
        })
    }

    pub async fn redeem(&self, host: Host, session: &str, prior: Option<&str>) -> Result<PathBuf> {
        let args = json!({"namespace":self.namespace,"agent":self.agent});
        // A crash or a lost response can resume only in the same local chat.
        let request = fingerprint(&json!([self.client.token, args, host.key(), session]));
        let path = onboarding::private_dir(&self.client.url)?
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
        if saved.url != self.client.url {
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
    let link = format!("{}/pair#v2/{agent}/{proof}", client.url);
    let guide = concat!(
        "https://github.com/supronivelo/suprowire/blob/v",
        env!("CARGO_PKG_VERSION"),
        "/docs/device.md"
    );
    let prompt = format!(
        "Pair this local project chat with {agent} using this single-use SuproWire link. Follow {guide} to install the verified client and plugin. Show the connection state.\n{link}"
    );
    Ok(
        json!({"namespace":namespace,"agent":agent,"expires_at":info["expires_at"],"link":link,"prompt":prompt}),
    )
}

#[derive(Args)]
pub struct PairDevice {
    /// Host of the current chat (automatically detected unless nested).
    #[arg(long)]
    client: Option<Host>,
}

pub async fn pair(opts: PairDevice) -> Result<Value> {
    let host = Host::detect(opts.client)?;
    let session = host.session(None)?;
    let mut input = String::new();
    std::io::stdin().take(2049).read_to_string(&mut input)?;
    if input.len() > 2048 {
        return Err(Error::invalid("device link length"));
    }
    let link = Link::parse(&input)?;
    let dest = Destination {
        client: Some(host),
        namespace: Some(link.namespace.clone()),
        ..Default::default()
    };
    pairing::connect_from(dest, Source::Device(&link)).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let bindings = pairing::status()?;
        let here = bindings["bindings"]
            .as_array()
            .and_then(|b| {
                b.iter().find(|r| {
                    r["session"] == session
                        && r["client"] == host.key()
                        && r["server"] == link.client.url
                        && r["namespace"] == link.namespace
                        && r["agent"] == link.agent
                })
            })
            .ok_or_else(|| Error::local("not_paired", "The chat pairing changed during setup."))?;
        if tokio::time::Instant::now() >= deadline
            || !matches!(
                here["state"].as_str(),
                Some("waiting" | "connecting" | "reconnecting")
            )
        {
            return Ok(here.clone());
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}
