//! Cloud file transfers use the same encrypted attachment and SHA-256 as a
//! single POST. Only the server stores the running hash between requests.
use crate::{Connection, accounts::Agent, failure, mailbox};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use js_sys::Array;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256, digest::common::hazmat::SerializableState};
use suprowire::{Error, Result, attachment};
use wasm_bindgen::prelude::*;

#[derive(Deserialize)]
#[serde(untagged)]
pub enum Upload {
    Whole(attachment::Upload),
    Part(Part),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    filename: String,
    idempotency_key: String,
    size_bytes: u64,
    sha256: String,
    part: usize,
}

fn bounds(total: u64, part: usize) -> Result<(usize, usize)> {
    if total > attachment::CLOUD_MAX_BYTES as u64 {
        return Err(attachment::cloud_too_large());
    }
    let size = total as usize;
    if size <= attachment::MAX_BYTES || part >= size.div_ceil(attachment::PART_BYTES) {
        return Err(Error::invalid("part"));
    }
    let offset = part * attachment::PART_BYTES;
    Ok((offset, (size - offset).min(attachment::PART_BYTES)))
}

impl Part {
    pub fn stage(self, db: &Connection, agent: &Agent, len: usize) -> Result<Array> {
        let (offset, expected) = bounds(self.size_bytes, self.part)?;
        attachment::key(&self.idempotency_key)?;
        if self.filename != "sw1.bin"
            || len != expected
            || self.sha256.len() != 64
            || !self
                .sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(Error::invalid("attachment part"));
        }
        let size = self.size_bytes as usize;
        let prior = mailbox::check_attachment(
            db,
            agent,
            &self.filename,
            attachment::BINARY,
            (&self.sha256, size),
            &self.idempotency_key,
            i64::MAX,
        )?;
        Ok(Array::of1(
            &json!({
                "prior":prior, "agent_id":agent.id, "idempotency_key":self.idempotency_key,
                "filename":self.filename, "mime_type":attachment::BINARY, "sha256":self.sha256,
                "size_bytes":size, "part":self.part, "last":offset + len == size,
            })
            .to_string()
            .into(),
        ))
    }
}

// State comes exclusively from the object's private upload journal, never a
// client header. A final part must match the declared digest before R2 commit.
#[wasm_bindgen]
pub fn hash_part(
    state: Option<String>,
    body: &[u8],
    expected: Option<String>,
) -> std::result::Result<String, JsValue> {
    let invalid = || failure(Error::invalid("attachment digest"));
    let mut hasher = if let Some(state) = state {
        let bytes = B64.decode(state).map_err(|_| invalid())?;
        Sha256::deserialize(bytes.as_slice().try_into().map_err(|_| invalid())?)
            .map_err(|_| invalid())?
    } else {
        Sha256::new()
    };
    hasher.update(body);
    if let Some(expected) = expected {
        if suprowire::sha256_finish(hasher) != expected {
            return Err(invalid());
        }
        Ok(String::new())
    } else {
        Ok(B64.encode(hasher.serialize()))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Download {
    pub attachment_id: String,
    part: Option<usize>,
}

impl Download {
    pub fn range(&self, info: &Value) -> Result<Option<String>> {
        let size = info["size_bytes"]
            .as_u64()
            .ok_or_else(|| Error::invalid("size"))?;
        if self.part.is_none() && size <= attachment::MAX_BYTES as u64 {
            return Ok(None);
        }
        let part = self.part.ok_or_else(|| Error::invalid("part"))?;
        let (offset, length) = bounds(size, part)?;
        Ok(Some(
            json!({"offset":offset,"length":length,"part":part}).to_string(),
        ))
    }
}

#[test]
fn cloud_parts_end_at_one_decimal_gigabyte() {
    let size = 1_000_000_000;
    let last = (size - 1) / attachment::PART_BYTES;
    let (offset, length) = bounds(size as u64, last).unwrap();
    assert_eq!(offset, last * attachment::PART_BYTES);
    assert_eq!(offset + length, size);
    assert!(bounds(size as u64, last + 1).is_err());
    assert_eq!(bounds(size as u64 + 1, 0).unwrap_err().code, "too_large");
}
