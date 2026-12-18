//! One-use invitations. The server sees a proof only during an authenticated
//! exchange. The new long-lived key is generated and stored by this client.
use crate::{
    client::{Client, bad_response},
    install, onboarding,
    pairing::{self, Destination, Host, Source},
    profile,
};
use serde_json::{Value, json};
use std::path::Path;
use suprowire::{Error, Result, fingerprint, member_link, name, token};

/// The one instruction every setup prompt gives the receiving chat.
pub const SETUP: &str = concat!(
    "Install the verified SuproWire client and plugin as described in https://github.com/supronivelo/suprowire/blob/v",
    env!("CARGO_PKG_VERSION"),
    "/docs/quickstart.md#install-the-client, then pipe this whole message to `suprowire connect` on stdin. Never put the link in command arguments, logs or replies."
);

/// A setup link: its kind (join, recover or v2), an exchange client for the proof and its scope.
pub struct Link {
    pub kind: String,
    pub client: Client,
    pub scope: String,
}

/// Find the one SuproWire link in a pasted setup prompt. Links travel on stdin, never in argv.
pub fn parse(text: &str) -> Result<Option<Link>> {
    let invalid = || Error::invalid("SuproWire setup link");
    let mut links = text.split_whitespace().filter(|w| w.contains("/pair#"));
    let Some(word) = links.next() else {
        return Ok(None);
    };
    if links.next().is_some() {
        return Err(Error::invalid("setup prompt (more than one link)"));
    }
    let word = word.trim_matches(|c: char| {
        matches!(
            c,
            '<' | '>' | '(' | ')' | '"' | '\'' | '`' | '.' | ',' | ';'
        )
    });
    let (url, fragment) = word.split_once("/pair#").ok_or_else(invalid)?;
    let (kind, rest) = fragment.split_once('/').ok_or_else(invalid)?;
    let (scope, proof) = rest.rsplit_once('/').ok_or_else(invalid)?;
    if !matches!(kind, "join" | "recover" | "v2") || !token(proof) || url.ends_with('/') {
        return Err(invalid());
    }
    Ok(Some(Link {
        kind: kind.into(),
        client: Client::new(&crate::cutover::setup_origin(url)?, proof.into())?,
        scope: scope.into(),
    }))
}

pub async fn invite(client: &Client, owner: &str) -> Result<Value> {
    let info = client.call("invite", json!({"owner":owner})).await?;
    account_link(client, owner, info, false)
}

pub fn account_link(client: &Client, owner: &str, info: Value, recovery: bool) -> Result<Value> {
    let namespace = info["namespace"].as_str().ok_or_else(bad_response)?;
    let proof = info["invitation"].as_str().ok_or_else(bad_response)?;
    if info["owner"] != owner || !info["expires_at"].is_string() {
        return Err(bad_response());
    }
    let link = member_link(client.endpoint(), namespace, owner, proof, recovery)?;
    let target = if namespace == suprowire::DEFAULT_NAMESPACE {
        "SuproWire".to_owned()
    } else {
        format!("the SuproWire workspace {namespace}")
    };
    let prompt = if recovery {
        format!(
            "Restore my existing account {owner} in {target}. {SETUP} Reconnect only this chat's previous address if it matches. Otherwise show my disabled addresses and ask which to reconnect.\n{link}"
        )
    } else {
        format!(
            "Join {target} as {owner} and connect this chat. {SETUP} The new address is shared with the workspace. If I ask to keep it private, add --private. Show my address, visibility and state.\n{link}"
        )
    };
    Ok(
        json!({"namespace":namespace,"owner":owner,"expires_at":info["expires_at"],"link":link,"prompt":prompt}),
    )
}

pub struct Member {
    pub(crate) client: Client,
    namespace: String,
    owner: String,
    recovery: bool,
}

impl Member {
    pub fn new(link: Link) -> Result<Self> {
        let recovery = match link.kind.as_str() {
            "join" => false,
            "recover" => true,
            _ => return Err(Error::invalid("membership link")),
        };
        let (namespace, owner) = link
            .scope
            .split_once('/')
            .filter(|(ns, owner)| name(ns) && name(owner))
            .ok_or_else(|| Error::invalid("membership link"))?;
        Ok(Self {
            namespace: namespace.into(),
            owner: owner.into(),
            client: link.client,
            recovery,
        })
    }
    pub async fn enroll(&self, path: &Path) -> Result<Value> {
        profile::provision(
            &self.client,
            path,
            if self.recovery { "restore" } else { "enroll" },
            json!({"namespace":self.namespace,"owner":self.owner}),
        )
        .await
    }

    /// The pairing lock is held and the chosen chat and account name are free.
    pub async fn redeem(&self, host: Host, session: &str, installed: bool) -> Result<()> {
        let path = self.destination(host, session)?;
        let info = self.save(&path, host, installed).await?;
        pairing::remember_owner(&path, &info)
    }

    fn destination(&self, host: Host, session: &str) -> Result<std::path::PathBuf> {
        let request = fingerprint(&json!([
            self.client.token,
            self.namespace,
            self.owner,
            host.key(),
            session
        ]));
        Ok(onboarding::private_dir(self.client.identity())?
            .join(if self.recovery { "recovery" } else { "members" })
            .join(request)
            .join("owner.json"))
    }

    async fn save(&self, path: &Path, host: Host, installed: bool) -> Result<Value> {
        // Resume if enrollment succeeded but local plugin installation was interrupted.
        if !path.try_exists()? {
            self.enroll(path).await?;
        }
        let saved = profile::load(path)?;
        if saved.identity() != self.client.identity() {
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
        Ok(info)
    }
}

pub async fn join(mut dest: Destination, link: Member, installed: bool) -> Result<Value> {
    if dest
        .workspace
        .as_deref()
        .is_some_and(|s| s != link.namespace)
        || dest
            .requested()?
            .is_some_and(|a| a.namespace != link.namespace || a.owner != link.owner)
        || dest.replace
    {
        return Err(Error::invalid("invited destination"));
    }
    dest.workspace = Some(link.namespace.clone());
    pairing::connect_from(dest, Source::Member(&link, installed)).await
}

pub async fn restore(link: Member, host: Host, installed: bool) -> Result<Value> {
    let session = host.session(None)?;
    let _guard = pairing::pairing_lock().await?;
    let path = link.destination(host, &session)?;
    pairing::check_recovery(link.client.identity(), &link.namespace, &link.owner, &path)?;
    let mut info = link.save(&path, host, installed).await?;
    let saved = profile::load(&path)?;
    let directory = saved.call("agents", json!({})).await?;
    let agents = directory["agents"].as_array().ok_or_else(bad_response)?;
    let previous = pairing::restore_owner(&path, &info, agents, host, &session)?;
    info["restored"] = json!(true);
    info["previous_address"] = json!(previous);
    info["addresses"] = json!(
        agents
            .iter()
            .map(|a| json!({"agent":a["agent"],"state":a["state"],"visibility":crate::visibility_label(&a["visibility"])}))
            .collect::<Vec<_>>()
    );
    Ok(info)
}
