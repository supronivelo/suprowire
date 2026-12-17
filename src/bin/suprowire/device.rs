//! Move one mailbox to this chat. The link proves a single redemption; the device creates its own key.
use crate::{
    client::{Client, bad_response},
    install, invitation, onboarding,
    pairing::{self, Destination, Host, Source},
    profile,
};
use clap::Args;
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
    let guide = invitation::GUIDE;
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
    /// Also start browser approval to manage your own addresses on this trusted Cloud computer.
    #[arg(long)]
    personal: bool,
}

pub async fn pair(opts: PairDevice) -> Result<Value> {
    let host = Host::detect(opts.client)?;
    let (client, agent) = invitation::read("v2")?;
    let namespace = Address::parse(&agent)
        .ok_or_else(|| Error::invalid("device address"))?
        .namespace
        .to_owned();
    let link = Link {
        client,
        namespace,
        agent,
    };
    if opts.personal {
        crate::workspace::tenant(link.client.endpoint())?;
        if !link.client.token.ends_with("-add") {
            return Err(Error::invalid("personal Cloud add-device link"));
        }
    }
    let dest = Destination {
        client: Some(host),
        namespace: Some(link.namespace.clone()),
        ..Default::default()
    };
    let mut result = pairing::connect_from(dest, Source::Device(&link)).await?;
    if opts.personal {
        // Pairing already committed. Never suggest replaying the link if the
        // independent request for address access could not be established.
        result["address_profile"] = match crate::cloud::device::personal(
            link.client.endpoint(),
            &link.agent,
        )
        .await
        {
            Ok(status) => status,
            Err(e) => json!({"state":"unavailable","error":e.code,"instructions":
                format!("Keep this pairing. Start 'suprowire cloud authorize {} --scope addresses --from {}' separately.",link.namespace,link.agent)}),
        };
    }
    Ok(result)
}
