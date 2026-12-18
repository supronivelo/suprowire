//! Cloud management is a local CLI operation. Never use an agent, an MCP
//! sender, or a delegated chat credential as a substitute for an owner.
use crate::{client::bad_response, cutover, invitation};
use serde_json::{Value, json};
use suprowire::{Address, Error, Result, origin, token};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

// Bindings can reach this check before Client::new validates a profile.
// Reuse origin's loopback and tenant ID checks and require the exact pin.
pub(crate) fn tenant(endpoint: &str) -> Result<(&str, &str)> {
    let invalid = || Error::local("not_cloud", "Select an enrolled SuproWire Cloud account.");
    let (base, org) = endpoint.split_once("/t/").ok_or_else(invalid)?;
    if !(endpoint.starts_with(cutover::CLOUD) || base.starts_with("http://"))
        || origin(endpoint).map_err(|_| invalid())? != endpoint
    {
        return Err(invalid());
    }
    Ok((base, org))
}

pub(crate) fn pair_response(
    info: &Value,
    address: &str,
    private: bool,
    endpoint: &str,
    credential: &str,
) -> Result<Value> {
    let target = Address::parse(address).ok_or_else(bad_response)?;
    if info["owner"] != target.owner || info["namespace"] != target.namespace {
        return Err(bad_response());
    }
    let prefix = format!(
        "{}/pair#join/{}/{}/",
        endpoint, target.namespace, target.owner
    );
    let link = verified_link(&info["link"], &prefix, credential)?;
    let visibility = if private {
        " Add --private: keep this address private."
    } else {
        ""
    };
    let setup = invitation::SETUP;
    let prompt = format!(
        "Connect this chat to SuproWire Cloud as {address}. {setup} Pass the address as `suprowire connect {address}`.{visibility} Keep my other chats connected. Report the address, visibility and state.\n{link}"
    );
    Ok(json!({"namespace":target.namespace,"agent":address,
                    "expires_at":expiry(info)?,"prompt":prompt}))
}

fn verified_link<'a>(value: &'a Value, prefix: &str, credential: &str) -> Result<&'a str> {
    value
        .as_str()
        .filter(|link| {
            link.strip_prefix(prefix)
                .is_some_and(|proof| token(proof) && proof != credential)
        })
        .ok_or_else(bad_response)
}

fn expiry(info: &Value) -> Result<String> {
    let ms = info["expiresAt"].as_i64().ok_or_else(bad_response)?;
    let time = OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000)
        .map_err(|_| bad_response())?;
    if time <= OffsetDateTime::now_utc() {
        return Err(bad_response());
    }
    time.format(&Rfc3339).map_err(|_| bad_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_exact_cloud_and_loopback_tenants_enable_cloud_features() {
        let org = "0123456789abcdef0123456789abcdef";
        for base in [
            "https://cloud.suprowire.dev",
            "http://localhost",
            "http://127.0.0.1:8080",
            "http://[::1]:8080",
        ] {
            let endpoint = format!("{base}/t/{org}");
            assert_eq!(tenant(&endpoint).unwrap(), (base, org));
        }
        for base in [
            "http://example.org",
            "http://192.0.2.1:8080",
            "http://localhost.example.org",
            "http://127.0.0.1:8080/proxy",
            "https://cloud.suprowire.dev.example.org",
            "https://cloud.suprowire.dev:443",
            "https://example.org",
        ] {
            let endpoint = format!("{base}/t/{org}");
            assert_eq!(
                tenant(&endpoint).unwrap_err().code,
                "not_cloud",
                "{endpoint}"
            );
        }
        for id in ["", "abc", &org.to_uppercase(), &format!("{org}/")] {
            let endpoint = format!("{}{id}", cutover::CLOUD);
            assert_eq!(
                tenant(&endpoint).unwrap_err().code,
                "not_cloud",
                "{endpoint}"
            );
        }
    }
}
