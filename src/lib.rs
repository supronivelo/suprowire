//! Shared v1 wire formats and validation for the local client and server.
pub mod attachment;
pub mod computer;
#[cfg(not(target_arch = "wasm32"))]
pub mod files;
pub mod images;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Serialize;
use serde_json::{Value, ser::Formatter};
use sha2::{Digest, Sha256};
use std::{
    fmt,
    io::{self, Write},
};
use uuid::Uuid;

pub const PAIR_PAGE: &str = include_str!("bin/suprowire-server/pair.html");
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Every request carries the client version. Servers refuse clients older than 3.0.
pub const VERSION_HEADER: &str = "suprowire-version";

/// A missing or malformed version counts as an old client. A release is
/// MAJOR.MINOR.PATCH, each at most nine digits without leading zeros, with an
/// optional pre-release or build suffix. src/client-versions.json holds the
/// cases that every server checks.
pub fn supported_client(version: Option<&str>) -> bool {
    let Some(version) = version.filter(|v| v.len() <= 80) else {
        return false;
    };
    let (release, suffix) = match version.find(['-', '+']) {
        Some(at) => (&version[..at], Some(&version[at + 1..])),
        None => (version, None),
    };
    let suffix_ok = suffix.is_none_or(|s| {
        (1..=64).contains(&s.len())
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'+' | b'-'))
    });
    let numbers: Vec<_> = release.split('.').collect();
    let number_ok = |n: &&str| {
        (1..=9).contains(&n.len())
            && n.bytes().all(|b| b.is_ascii_digit())
            && (n.len() == 1 || !n.starts_with('0'))
    };
    suffix_ok
        && numbers.len() == 3
        && numbers.iter().all(number_ok)
        && numbers[0].parse::<u32>().is_ok_and(|major| major >= 3)
}

pub fn upgrade_required() -> Error {
    Error::new(
        426,
        "upgrade_required",
        "This server needs SuproWire 3.0 or later. Run 'suprowire update now' or reinstall the client.",
    )
}

pub type Result<T> = std::result::Result<T, Error>;

/// Only safe messages cross the HTTP, MCP and terminal boundaries.
#[derive(Debug)]
pub struct Error {
    pub status: u16,
    pub code: String,
    pub message: String,
    /// Local error codes only. Do not retain SQLite messages, SQL or values.
    #[cfg(not(target_arch = "wasm32"))]
    pub sqlite: Option<rusqlite::ffi::Error>,
    /// Set for every local SQLite failure, including those without a result
    /// code. A server error with the same code never sets it.
    #[cfg(not(target_arch = "wasm32"))]
    pub local_storage: bool,
}

impl Error {
    pub fn new(status: u16, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            status,
            code: code.into(),
            message: message.into(),
            #[cfg(not(target_arch = "wasm32"))]
            sqlite: None,
            #[cfg(not(target_arch = "wasm32"))]
            local_storage: false,
        }
    }

    pub fn invalid(field: &str) -> Self {
        Self::new(400, "invalid_arguments", format!("Invalid {field}."))
    }

    pub fn local(code: &str, message: impl Into<String>) -> Self {
        Self::new(0, code, message)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(err: io::Error) -> Self {
        Self::new(
            500,
            "io_error",
            format!(
                "Local I/O failed ({}). Check paths and permissions.",
                err.kind()
            ),
        )
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl From<rusqlite::Error> for Error {
    fn from(err: rusqlite::Error) -> Self {
        let mut failure = Self::new(
            503,
            "storage_unavailable",
            "Storage temporarily unavailable.",
        );
        failure.sqlite = err.sqlite_error().copied();
        failure.local_storage = true;
        failure
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl From<tokio::task::JoinError> for Error {
    fn from(_: tokio::task::JoinError) -> Self {
        Self::new(500, "internal_error", "Internal error.")
    }
}

pub fn name(s: &str) -> bool {
    (1..=32).contains(&s.len())
        && s.as_bytes()[0].is_ascii_lowercase()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
}

pub fn origin(value: &str) -> Result<String> {
    use std::net::{IpAddr, Ipv6Addr};
    let bad = || {
        Error::local(
            "invalid_url",
            "Use an HTTPS origin or an HTTP loopback origin.",
        )
    };
    let value = value.strip_suffix('/').unwrap_or(value);
    let (scheme, endpoint) = value.split_once("://").ok_or_else(bad)?;
    // The hosted gateway scopes a complete v1 installation to a single team.
    // Do not allow arbitrary path prefixes, escapes or relative segments.
    let authority = if let Some((authority, id)) = endpoint.split_once("/t/") {
        if id.len() != 32
            || !id
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err(bad());
        }
        authority
    } else {
        endpoint
    };
    if !matches!(scheme, "http" | "https") {
        return Err(bad());
    }
    let (host, port) = if let Some(ip) = authority.strip_prefix('[') {
        let (ip, suffix) = ip.split_once(']').ok_or_else(bad)?;
        ip.parse::<Ipv6Addr>().map_err(|_| bad())?;
        (
            ip,
            if suffix.is_empty() {
                None
            } else {
                Some(suffix.strip_prefix(':').ok_or_else(bad)?)
            },
        )
    } else {
        let (host, port) = authority
            .split_once(':')
            .map_or((authority, None), |(h, p)| (h, Some(p)));
        if host.is_empty()
            || host.starts_with('.')
            || host.contains("..")
            || !host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return Err(bad());
        }
        (host, port)
    };
    if let Some(p) = port
        && (!p.bytes().all(|b| b.is_ascii_digit()) || p.parse::<u16>().unwrap_or(0) == 0)
    {
        return Err(bad());
    }
    if scheme == "http"
        && !host.eq_ignore_ascii_case("localhost")
        && !host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
    {
        return Err(bad());
    }
    Ok(value.to_ascii_lowercase())
}

/// The one-use proof stays in the URL fragment. Only a client can redeem it.
pub fn member_link(
    url: &str,
    namespace: &str,
    owner: &str,
    proof: &str,
    recovery: bool,
) -> Result<String> {
    if !name(namespace) || !name(owner) || !token(proof) {
        return Err(Error::invalid("member invitation"));
    }
    let kind = if recovery { "recover" } else { "join" };
    Ok(format!(
        "{}/pair#{kind}/{namespace}/{owner}/{proof}",
        origin(url)?
    ))
}

pub const DEFAULT_NAMESPACE: &str = "default";

/// The short form always targets the default namespace, regardless of the
/// selected profile. Each address has exactly one canonical spelling.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Address<'a> {
    pub owner: &'a str,
    pub namespace: &'a str,
    pub agent: &'a str,
}

impl<'a> Address<'a> {
    pub fn parse(input: &'a str) -> Option<Self> {
        let (owner, suffix) = input.split_once('/')?;
        let (namespace, agent) = match suffix.split_once('/') {
            Some((DEFAULT_NAMESPACE, _)) => return None,
            Some(parts) => parts,
            None => (DEFAULT_NAMESPACE, suffix),
        };
        (name(owner) && name(namespace) && name(agent)).then_some(Self {
            owner,
            namespace,
            agent,
        })
    }
}

impl fmt::Display for Address<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.namespace == DEFAULT_NAMESPACE {
            write!(f, "{}/{}", self.owner, self.agent)
        } else {
            write!(f, "{}/{}/{}", self.owner, self.namespace, self.agent)
        }
    }
}

/// Accept an address in any letter case or with the explicit default
/// namespace, such as `Alice/Default/QA`, and return its single canonical
/// spelling `alice/qa`. Valid names are lowercase only, so this never merges
/// two existing addresses. Signatures, the directory and every comparison use
/// the canonical form. Other input is only lowercased.
pub fn canonical_input(input: &str) -> String {
    let input = input.to_ascii_lowercase();
    let mut parts = input.split('/');
    if let (Some(owner), Some(DEFAULT_NAMESPACE), Some(agent), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
        && name(owner)
        && name(agent)
    {
        return format!("{owner}/{agent}");
    }
    input
}

/// Slashes always denote a canonical address. A colon qualifies a name
/// with its owner inside the sending agent's own namespace.
pub fn recipient(s: &str) -> bool {
    Address::parse(s).is_some()
        || name(s)
        || s.split_once(':')
            .is_some_and(|(owner, agent)| name(owner) && name(agent))
}

pub fn token(s: &str) -> bool {
    s.len() == 43
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

pub fn new_token() -> Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes)
        .map_err(|_| Error::new(500, "entropy", "Cannot generate a secure key."))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub fn canonical_id(s: &str) -> bool {
    Uuid::try_parse(s).is_ok_and(|id| id.to_string() == s)
}

/// Bind the two canonical directory names at acceptance, before either
/// can be renamed. A valid SuproWire address never contains a newline.
pub fn address_hash(sender: &str, recipient: &str) -> String {
    sha256(format!("{sender}\n{recipient}"))
}

pub fn sha256(bytes: impl AsRef<[u8]>) -> String {
    sha256_finish(Sha256::new().chain_update(bytes))
}

pub fn sha256_finish(hasher: Sha256) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(64);
    for b in hasher.finalize() {
        write!(out, "{b:02x}").unwrap();
    }
    out
}

// Schema 1 stored SHA-256 of json.dumps(..., sort_keys=True). serde_json::Value
// sorts object keys. Keep Python's separators, ASCII escaping and surrogate pairs
// for receipts, pending profile fingerprints and notification ledger names.
struct SchemaOne;
impl Formatter for SchemaOne {
    fn begin_array_value<W: ?Sized + Write>(&mut self, w: &mut W, first: bool) -> io::Result<()> {
        if first { Ok(()) } else { w.write_all(b", ") }
    }

    fn begin_object_key<W: ?Sized + Write>(&mut self, w: &mut W, first: bool) -> io::Result<()> {
        self.begin_array_value(w, first)
    }

    fn begin_object_value<W: ?Sized + Write>(&mut self, w: &mut W) -> io::Result<()> {
        w.write_all(b": ")
    }

    fn write_string_fragment<W: ?Sized + Write>(&mut self, w: &mut W, s: &str) -> io::Result<()> {
        for unit in s.encode_utf16() {
            if unit < 0x7f {
                w.write_all(&[unit as u8])?;
            } else {
                write!(w, "\\u{unit:04x}")?;
            }
        }
        Ok(())
    }
}

pub fn fingerprint(value: &Value) -> String {
    let mut bytes = Vec::new();
    value
        .serialize(&mut serde_json::Serializer::with_formatter(
            &mut bytes, SchemaOne,
        ))
        .expect("writing JSON to memory");
    sha256(bytes)
}

/// Text operations allowed on the agent WebSocket. Management and file transfer
/// deliberately have no representation on this transport.
pub fn realtime(action: &str) -> bool {
    matches!(
        action,
        "suprowire_identity"
            | "suprowire_keys"
            | "suprowire_send"
            | "suprowire_reply"
            | "suprowire_inbox"
            | "suprowire_thread"
            | "suprowire_acknowledge"
            | "suprowire_delivery"
            | "suprowire_delivered"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, ImageFormat};
    use serde_json::json;
    use std::io::Cursor;

    #[test]
    fn client_versions_follow_the_shared_cases() {
        let cases: serde_json::Value =
            serde_json::from_str(include_str!("client-versions.json")).unwrap();
        for (group, expected) in [("supported", true), ("refused", false)] {
            for case in cases[group].as_array().unwrap() {
                assert_eq!(supported_client(case.as_str()), expected, "{case}");
            }
        }
    }

    #[test]
    fn schema_one_hashes_match_python_including_unicode() {
        let send = json!(["relay_send",{"idempotency_key":"test-key","subject":"Řešení 📫",
            "body":"A\n\"\t🔑 \u{7f}","attachment_ids":[],"to":"alice/review"}]);
        assert_eq!(
            fingerprint(&send),
            "b25c0bda661a60574c843918fa4347704a9bd226c321f8cd467f2993dbad9cb3"
        );
        let url = "http://127.0.0.1:8080";
        assert_eq!(
            fingerprint(&json!([url, "team", "alice/review"])),
            "dc148504933386b2d5b592d5afa056f07416848107741639ed814cf40d3ecb42"
        );
        assert_eq!(
            fingerprint(&json!([url,null,"enroll",{"invitation":"I".repeat(43)}])),
            "d098555633eefd1a95fe89dda5adfc14f5630c6c6556d9c1050269489c3c6152"
        );
    }

    #[test]
    fn credentials_and_names_have_distinct_grammars() {
        let key = new_token().unwrap();
        assert!(token(&key));
        assert_ne!(key, new_token().unwrap());
        for v in [
            "",
            "Aa",
            "a/b",
            "a.b",
            "-bad",
            "alice\n",
            "čau",
            "123",
            &"a".repeat(33),
        ] {
            assert!(!name(v))
        }
        assert!(name(&"a".repeat(32)));
        for s in [
            "alice/qa_2",
            "alice/team/qa",
            "alice/default",
            "alice/a-b/c_d",
        ] {
            assert_eq!(Address::parse(s).unwrap().to_string(), s);
        }
        assert_eq!(Address::parse("alice/qa").unwrap().namespace, "default");
        for s in [
            "alice/default/qa",
            "alice//qa",
            "alice/team/",
            "/team/qa",
            "alice/qa/extra/name",
            "alice/QA/x",
            "a",
            "alice/../code",
        ] {
            assert!(Address::parse(s).is_none());
        }
        assert!(canonical_id(&Uuid::new_v4().to_string()));
        assert!(!canonical_id("A022675D-7B7A-4907-9F3F-43E3A7ED3E17"));
    }

    #[test]
    fn an_explicit_default_namespace_is_accepted_only_as_input() {
        assert_eq!(canonical_input("alice/default/qa"), "alice/qa");
        for (input, canonical) in [
            ("Alice/Default/QA", "alice/qa"),
            ("alice/DEFAULT/qa", "alice/qa"),
            ("Alice/Shop/QA", "alice/shop/qa"),
            ("Alice/QA", "alice/qa"),
            ("Claude", "claude"),
            ("Bob:Review", "bob:review"),
        ] {
            assert_eq!(canonical_input(input), canonical);
            assert!(recipient(&canonical_input(input)), "{input}");
        }
        assert_eq!(
            Address::parse(&canonical_input("alice/default/qa"))
                .unwrap()
                .namespace,
            DEFAULT_NAMESPACE
        );
        // The canonical spelling stays the only one the parser accepts.
        assert!(Address::parse("alice/default/qa").is_none());
        for s in [
            "alice/qa",
            "alice/team/qa",
            "alice/default",
            "qa",
            "alice:qa",
            "alice/default/",
            "/default/qa",
            "alice/default/qa/x",
        ] {
            assert_eq!(canonical_input(s), s);
        }
    }

    fn image_bytes(fmt: ImageFormat, w: u32, h: u32) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(w, h)
            .write_to(&mut bytes, fmt)
            .unwrap();
        bytes.into_inner()
    }

    #[test]
    fn images_must_decode_in_the_declared_format() {
        for (fmt, mime) in [
            (ImageFormat::Png, "image/png"),
            (ImageFormat::Jpeg, "image/jpeg"),
            (ImageFormat::WebP, "image/webp"),
        ] {
            let raw = image_bytes(fmt, 3, 2);
            images::check(&raw, mime).unwrap();
            assert!(images::check(&raw[..raw.len() / 2], mime).is_err());
            for wrong in ["image/png", "image/jpeg", "image/webp", "image/gif"] {
                if wrong != mime {
                    assert!(images::check(&raw, wrong).is_err())
                }
            }
        }
        assert!(images::check(&image_bytes(ImageFormat::Png, 8193, 1), "image/png").is_err());
        assert!(images::check(&vec![0; images::MAX_BYTES + 1], "image/jpeg").is_err());
    }
}
