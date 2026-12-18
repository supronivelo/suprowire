//! The one entry command. A setup prompt, a link or a first installation key
//! arrives on stdin, never in argv. Without one, use an account on this computer.
use crate::{
    device,
    invitation::{self, Member},
    onboarding,
    pairing::{self, Destination, Host, Source},
};
use clap::Args;
use serde_json::Value;
use std::{
    io::{IsTerminal, Read},
    path::Path,
    sync::mpsc,
    time::Duration,
};
use suprowire::{Error, Result, token};

/// A setup prompt is short text plus one link.
const MAX_INPUT: u64 = 4096;

#[derive(Args)]
pub struct Connect {
    #[command(flatten)]
    pub destination: Destination,
    /// Server URL or Cloud organization endpoint. Required with a first installation key.
    #[arg(long, conflicts_with = "profile")]
    pub server: Option<String>,
    /// Re-enable this exact disabled address with a fresh key after account recovery.
    #[arg(long, requires = "address", conflicts_with_all = ["shared", "private", "profile"])]
    pub reactivate: bool,
    /// First administrator's username on a new server.
    #[arg(long, value_parser = crate::name_arg)]
    pub owner: Option<String>,
    /// The plugin is already installed on this computer.
    #[arg(long)]
    pub installed: bool,
}

/// Read a piped setup prompt. A terminal or an idle pipe means there is none.
fn piped() -> Result<Option<String>> {
    if std::io::stdin().is_terminal() {
        return Ok(None);
    }
    let (tx, rx) = mpsc::channel();
    // A detached reader never delays exit when the caller keeps stdin open.
    std::thread::spawn(move || {
        let mut text = String::new();
        let read = std::io::stdin()
            .take(MAX_INPUT + 1)
            .read_to_string(&mut text)
            .map(|_| text);
        let _ = tx.send(read);
    });
    match rx.recv_timeout(Duration::from_secs(2)) {
        Ok(Ok(text)) if text.len() as u64 > MAX_INPUT => {
            Err(Error::invalid("setup prompt (too long)"))
        }
        Ok(Ok(text)) => Ok(Some(text).filter(|t| !t.trim().is_empty())),
        Ok(Err(_)) => Err(Error::invalid("setup prompt")),
        Err(_) => Ok(None),
    }
}

pub async fn run(opts: Connect, profile: Option<&Path>) -> Result<Value> {
    let Connect {
        destination,
        server,
        reactivate,
        owner,
        installed,
    } = opts;
    let Some(text) = piped()? else {
        if owner.is_some() {
            return Err(Error::invalid("--owner without a first installation key"));
        }
        return if reactivate {
            pairing::connect_from(destination, Source::Reactivate(server.as_deref())).await
        } else {
            pairing::connect(destination, profile, server.as_deref()).await
        };
    };
    if reactivate || profile.is_some() {
        return Err(Error::invalid(
            "setup prompt with --reactivate or --profile",
        ));
    }
    let Some(link) = invitation::parse(&text)? else {
        let key = text.trim();
        if !token(key) {
            return Err(Error::invalid("setup prompt (no SuproWire link)"));
        }
        let server = server.ok_or_else(|| {
            Error::local(
                "server_required",
                "A first installation key needs --server with your SuproWire URL.",
            )
        })?;
        return onboarding::first_install(destination, &server, key, owner, installed).await;
    };
    if owner.is_some() || server.is_some() {
        return Err(Error::invalid("--owner or --server with a setup link"));
    }
    match link.kind.as_str() {
        "v2" => {
            if !names_link(&destination, &link.scope) {
                return Err(Error::invalid(
                    "destination (the setup link already names the address)",
                ));
            }
            device::pair(link, Host::detect(destination.client)?).await
        }
        "recover" => {
            if destination.address.is_some() || destination.name.is_some() {
                return Err(Error::invalid("destination for account recovery"));
            }
            let host = Host::detect(destination.client)?;
            invitation::restore(Member::new(link)?, host, installed).await
        }
        _ => invitation::join(destination, Member::new(link)?, installed).await,
    }
}

// A computer or move link names its address. A --name that repeats it is
// harmless. Any other destination would silently be ignored, so refuse it.
fn names_link(destination: &Destination, scope: &str) -> bool {
    destination.address.is_none()
        && !destination.shared
        && !destination.private
        && destination
            .name
            .as_deref()
            .is_none_or(|name| scope.rsplit('/').next() == Some(name))
}

/// Save only the owner account for a scripted --profile. Never pairs a chat.
pub async fn enroll(path: &Path) -> Result<Value> {
    let text = piped()?.ok_or_else(|| Error::invalid("membership link on stdin"))?;
    let link = invitation::parse(&text)?.ok_or_else(|| Error::invalid("membership link"))?;
    Member::new(link)?.enroll(path).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setup_prompt_yields_its_one_link() {
        let proof = "a".repeat(43);
        let prompt = format!(
            "Join SuproWire as bob and connect this chat. Pipe it.\nhttp://127.0.0.1:9/pair#join/team/bob/{proof}\n"
        );
        let link = invitation::parse(&prompt).unwrap().unwrap();
        assert_eq!(
            (link.kind.as_str(), link.scope.as_str()),
            ("join", "team/bob")
        );
        let quoted = format!("Use <http://127.0.0.1:9/pair#v2/bob/team/qa/{proof}>.");
        let link = invitation::parse(&quoted).unwrap().unwrap();
        assert_eq!(
            (link.kind.as_str(), link.scope.as_str()),
            ("v2", "bob/team/qa")
        );
        assert!(invitation::parse("no link here").unwrap().is_none());
        let named = |name: Option<&str>, private| {
            names_link(
                &Destination {
                    name: name.map(Into::into),
                    private,
                    ..Destination::default()
                },
                "bob/team/laptop",
            )
        };
        assert!(named(None, false) && named(Some("laptop"), false));
        assert!(!named(Some("desktop"), false) && !named(None, true));
        let twice = format!("{prompt} {prompt}");
        assert!(invitation::parse(&twice).is_err());
        let unknown = format!("http://127.0.0.1:9/pair#other/team/bob/{proof}");
        assert!(invitation::parse(&unknown).is_err());
    }
}
