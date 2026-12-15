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

// Shared by the native sender and the Cloud upload and download handlers.
// Validate the wire size before converting it to a wasm32 offset.
pub fn part_bounds(total: u64, part: usize) -> Result<(usize, usize)> {
    if total > CLOUD_MAX_BYTES as u64 {
        return Err(cloud_too_large());
    }
    let size = total as usize;
    if size <= MAX_BYTES || part >= size.div_ceil(PART_BYTES) {
        return Err(Error::invalid("part"));
    }
    let offset = part * PART_BYTES;
    Ok((offset, (size - offset).min(PART_BYTES)))
}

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

#[test]
fn cloud_parts_end_at_one_decimal_gigabyte() {
    let size = 1_000_000_000;
    let last = (size - 1) / PART_BYTES;
    let (offset, length) = part_bounds(size as u64, last).unwrap();
    assert_eq!(offset, last * PART_BYTES);
    assert_eq!(offset + length, size);
    assert!(part_bounds(size as u64, last + 1).is_err());
    assert_eq!(
        part_bounds(size as u64 + 1, 0).unwrap_err().code,
        "too_large"
    );
}
