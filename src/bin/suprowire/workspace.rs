//! Cloud management is a local CLI operation. Never use an agent, an MCP
//! sender, or a delegated chat credential as a substitute for an owner.
use crate::{client::bad_response, cutover};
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

/// Check an Add this computer answer before showing Cloud's prompt. It must
/// carry exactly one setup link for this organization and never this
/// computer's own Cloud credential.
pub(crate) fn computer_response(
    info: &Value,
    workspace: &str,
    name: Option<&str>,
    private: bool,
    endpoint: &str,
    credential: &str,
) -> Result<Value> {
    let link = info["link"].as_str().ok_or_else(bad_response)?;
    let prompt = info["prompt"].as_str().ok_or_else(bad_response)?;
    let address = match (&info["address"], name) {
        (Value::Null, None) => None,
        (Value::String(address), Some(name)) => Address::parse(address)
            .filter(|a| a.agent == name)
            .map(|_| address.as_str()),
        _ => None,
    };
    let (kind, rest) = link
        .strip_prefix(&format!("{endpoint}/pair#"))
        .and_then(|rest| rest.split_once('/'))
        .ok_or_else(bad_response)?;
    let (scope, proof) = rest.rsplit_once('/').ok_or_else(bad_response)?;
    let valid = match kind {
        // The first chat in a workspace joins it, with or without a chosen name.
        "join" => scope.split('/').count() == 2 && (name.is_none() || address.is_some()),
        // Later computers redeem a one-time link for the new address.
        "v2" => address == Some(scope) && proof.ends_with("-add"),
        _ => false,
    };
    let links = prompt.split_whitespace().filter(|w| w.contains("/pair#"));
    if !valid
        || !token(proof)
        || proof == credential
        || info["visible"] != json!(!private)
        || links.count() != 1
        || !prompt.contains(link)
        || prompt.chars().any(|c| c.is_control() && c != '\n')
    {
        return Err(bad_response());
    }
    Ok(json!({
        "workspace": workspace,
        "address": address,
        "visibility": if private { "private" } else { "shared" },
        "expires_at": expiry(info)?,
        "prompt": prompt,
    }))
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
