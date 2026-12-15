//! File bodies are opaque bytes. Only the small metadata header needs encoding.
use crate::{Error, Result};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

pub const MAX_BYTES: usize = 16 * 1024 * 1024;
// Protocol ceiling. The organization may have a lower upload limit.
// Large Cloud attachments still travel in requests below the legacy body limit.
pub const CLOUD_MAX_BYTES: usize = 1_000_000_000;
pub const PART_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_PER_MESSAGE: usize = 4;
pub const BINARY: &str = "application/octet-stream";
pub const HEADER: &str = "suprowire-attachment";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Upload {
    pub filename: String,
    pub idempotency_key: String,
}

impl Upload {
    pub fn validate(&self) -> Result<()> {
        filename(&self.filename)?;
        key(&self.idempotency_key)
    }
}

pub fn encode(metadata: &impl Serialize) -> Result<String> {
    let bytes = serde_json::to_vec(metadata).map_err(|_| Error::invalid("attachment metadata"))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub fn decode<T: DeserializeOwned>(value: &str) -> Result<T> {
    let invalid = || Error::invalid("attachment metadata");
    if value.len() > 2048 {
        return Err(invalid());
    }
    let bytes = URL_SAFE_NO_PAD.decode(value).map_err(|_| invalid())?;
    serde_json::from_slice(&bytes).map_err(|_| invalid())
}

pub fn filename(s: &str) -> Result<()> {
    if matches!(s, "" | "." | "..")
        || s.trim() != s
        || s.len() > 160
        || s.chars().any(|c| {
            c.is_control()
                || matches!(c,'/'|'\\'|':'|'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
    {
        return Err(Error::invalid("filename"));
    }
    Ok(())
}

pub fn key(s: &str) -> Result<()> {
    if !(8..=128).contains(&s.len())
        || !s
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
    {
        return Err(Error::invalid("idempotency_key"));
    }
    Ok(())
}

pub fn too_large() -> Error {
    Error::new(413, "too_large", "A file may be at most 16 MiB.")
}

pub fn cloud_too_large() -> Error {
    Error::new(413, "too_large", "A Cloud file may be at most 1 GB.")
}
