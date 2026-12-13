//! An operator-approved move of one SuproWire-operated mailbox. Authority
//! comes from the signed client release, never DNS, /health or a redirect.
//! Keep the original local identity for chats, pending retries and cursors.
use std::borrow::Cow;
use suprowire::{Result, origin, sha256};

pub const CLOUD: &str = "https://cloud.suprowire.dev/t/";

struct Move {
    // SHA-256(source + LF + destination), both exact canonical URLs.
    pair: &'static str,
    destination: &'static str,
    // The tenant ID XOR the first 16 bytes of SHA-256(source). This keeps
    // literal deployment identifiers out of source, not a secret or a key.
    tenant_delta: u128,
}

const RETIRED: Move = Move {
    pair: "59b2c79ea4bf4f56170373f06e18aeca80bbee77a5a62f89019cd673783e0328",
    destination: "fe1728ccc95de6e20aeef67f344cb9829a9f42267ee656e6f27f865cf21d9bea",
    tenant_delta: 0xc8504f36a7d92d52ddfd07c736902181,
};

impl Move {
    fn endpoint<'a>(&self, source: &'a str) -> Cow<'a, str> {
        // Only a single HTTPS label under our own domain can ever move.
        let Some(label) = source
            .strip_prefix("https://")
            .and_then(|s| s.strip_suffix(".suprowire.dev"))
        else {
            return Cow::Borrowed(source);
        };
        if !suprowire::name(label) || label == "cloud" {
            return Cow::Borrowed(source);
        }
        let prefix = u128::from_str_radix(&sha256(source)[..32], 16).expect("SHA-256 hex");
        let team = self.tenant_delta ^ prefix;
        let target = format!("{CLOUD}{team:032x}");
        if sha256(format!("{source}\n{target}")) == self.pair && sha256(&target) == self.destination
        {
            Cow::Owned(target)
        } else {
            Cow::Borrowed(source)
        }
    }

    fn local(&self, input: String, known: Vec<String>) -> String {
        if known.contains(&input) {
            return input;
        }
        known
            .into_iter()
            .find(|url| self.endpoint(url) == input)
            .unwrap_or(input)
    }
}

pub fn endpoint(source: &str) -> Cow<'_, str> {
    RETIRED.endpoint(source)
}

// A fresh Cloud invitation on an already paired computer must find the
// existing local namespace. Never merge two independently configured pins.
pub fn setup_origin(input: &str) -> Result<String> {
    let url = endpoint(&origin(input)?).into_owned();
    if url.starts_with(CLOUD) && sha256(&url) == RETIRED.destination {
        return Ok(RETIRED.local(url, crate::pairing::origins()?));
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: Move = Move {
        pair: "7c9e39c55079cedd4d81c0b4a38589f1e5f6362548a9b9effbe2e6faff50ef5e",
        destination: "cae2e025b8c36519057d105333ae30e7e6dea850d4058784781e6bc3d4a6f40b",
        tenant_delta: 0x43ac64a1495b0309a9a125f050bc034f,
    };
    const OLD: &str = "https://retired.suprowire.dev";
    const NEW: &str = "https://cloud.suprowire.dev/t/0123456789abcdef0123456789abcdef";

    #[test]
    fn exact_pair_only() {
        let source = origin("https://Retired.SuproWire.dev/").unwrap();
        assert_eq!(EXAMPLE.endpoint(&source), NEW);
        for other in [
            NEW,
            "https://retired.suprowire.dev:443",
            "https://another.suprowire.dev",
            "https://retired.suprowire.dev.evil.org",
            "https://a.retired.suprowire.dev",
            "http://localhost",
            "https://retired.suprowire.dev/t/0123456789abcdef0123456789abcdef",
        ] {
            assert_eq!(EXAMPLE.endpoint(other), other);
        }
        assert_eq!(endpoint(OLD), OLD);
    }

    #[test]
    fn inconsistent_pins_cannot_split_legacy_and_cloud_identities() {
        for broken in [
            Move {
                destination: RETIRED.destination,
                ..EXAMPLE
            },
            Move {
                pair: RETIRED.pair,
                ..EXAMPLE
            },
            Move {
                tenant_delta: EXAMPLE.tenant_delta ^ 1,
                ..EXAMPLE
            },
        ] {
            assert_eq!(broken.endpoint(OLD), OLD);
            assert_eq!(broken.local(NEW.into(), vec![OLD.into()]), NEW);
        }
    }

    #[test]
    fn cloud_links_keep_existing_local_identity_only_after_a_matching_move() {
        assert_eq!(EXAMPLE.local(NEW.into(), vec![OLD.into()]), OLD);
        assert_eq!(EXAMPLE.local(NEW.into(), vec![]), NEW);
        assert_eq!(EXAMPLE.local(NEW.into(), vec![OLD.into(), NEW.into()]), NEW);
        assert_eq!(
            EXAMPLE.local(NEW.into(), vec!["https://other.example".into()]),
            NEW
        );
    }
}
