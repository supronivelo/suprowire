//! A file can be uploaded before the recipient is known. Its independent
//! content key and detached tag travel ONLY in authenticated message content.
use super::*;
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD as B64},
};
use chacha20poly1305::{AeadInOut, KeyInit, XChaCha20Poly1305};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use suprowire::{attachment, fingerprint, images, sha256};
use zeroize::Zeroizing;

const FILE_AAD: &[u8] = b"SuproWire/sw1/file";
const MARKER: &str = "sw1.bin";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FileKey {
    pub id: String,
    filename: String,
    mime_type: String,
    size_bytes: usize,
    sha256: String,
    ciphertext_hash: String,
    key: String,
    nonce: String,
    tag: String,
}

impl FileKey {
    fn public(&self, remote: &Value) -> Result<Value> {
        attachment::filename(&self.filename)?;
        if !canonical_id(&self.id)
            || remote["id"] != self.id
            || remote["filename"] != MARKER
            || remote["mime_type"] != attachment::BINARY
            || remote["size_bytes"] != self.size_bytes
            || self.size_bytes > attachment::CLOUD_MAX_BYTES
            || (self.mime_type != attachment::BINARY && self.size_bytes > images::MAX_BYTES)
            || remote["sha256"] != self.ciphertext_hash
            || !matches!(
                self.mime_type.as_str(),
                attachment::BINARY | "image/png" | "image/jpeg" | "image/webp"
            )
            || self.sha256.len() != 64
            || !self.sha256.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(crypto::invalid());
        }
        Ok(
            json!({"id":self.id,"filename":self.filename,"mime_type":self.mime_type,
            "size_bytes":self.size_bytes,"sha256":self.sha256,"created_at":remote["created_at"]}),
        )
    }

    pub fn remember(&self, v: &Vault, remote: &Value) -> Result<Value> {
        let clear = self.public(remote)?;
        let value = serde_json::to_string(self).map_err(|_| crypto::invalid())?;
        if let Some(cache) = &v.inbox {
            use vault::inbox::{Fact, Table};
            if let Some(prior) = cache.get(Table::Descriptor, &self.id) {
                if *prior != Fact::Descriptor(value) {
                    return Err(crypto::invalid());
                }
            } else if let Some(saved) =
                v.db.query_row(
                    "SELECT value FROM descriptors WHERE id=?",
                    [&self.id],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
            {
                if saved != value {
                    return Err(crypto::invalid());
                }
            } else {
                cache.stage(&self.id, Fact::Descriptor(value))?;
            }
            return Ok(clear);
        }
        vault::inbox::Fact::Descriptor(value).save(&v.db, &self.id)?;
        Ok(clear)
    }
}

pub(super) fn find(v: &Vault, id: &str) -> Result<Option<FileKey>> {
    if !canonical_id(id) {
        return Err(Error::invalid("attachment_id"));
    }
    let saved: Option<String> =
        v.db.query_row("SELECT value FROM descriptors WHERE id=?", [id], |r| {
            r.get(0)
        })
        .optional()?;
    saved
        .map(|s| serde_json::from_str(&s).map_err(|_| crypto::invalid()))
        .transpose()
}

// This optional hint is advisory. Newer servers may use finer units or
// support larger files. The client ceiling and server checks still apply.
fn cloud_upload_limit(record: &Value) -> usize {
    record["file_limit_bytes"]
        .as_u64()
        .filter(|&bytes| bytes > 0)
        .unwrap_or(256_000_000)
        .min(attachment::CLOUD_MAX_BYTES as u64) as usize
}

pub async fn upload(
    c: &Client,
    meta: &attachment::Upload,
    mime: &str,
    mut bytes: Vec<u8>,
) -> Result<Value> {
    meta.validate()?;
    if bytes.len() > c.file_limit() {
        return Err(if c.file_limit() == attachment::CLOUD_MAX_BYTES {
            attachment::cloud_too_large()
        } else {
            attachment::too_large()
        });
    }
    let mut vault = Vault::open(c)?;
    let record = directory(c, &mut vault, json!({})).await?;
    let hash = sha256(&bytes);
    let digest = fingerprint(&json!([meta.filename, mime, hash]));
    if c.file_limit() == attachment::CLOUD_MAX_BYTES {
        // Hosts predating organization limits accept at most 256 MB. Check
        // before consuming the idempotency key, but let an identical retry
        // recover a committed result even if the quota has since decreased.
        let limit = cloud_upload_limit(&record);
        if bytes.len() > limit
            && vault
                .attempt("file", &meta.idempotency_key, &digest, None)?
                .is_none()
        {
            let size = if limit.is_multiple_of(1_000_000) {
                format!("{} MB", limit / 1_000_000)
            } else {
                format!("{limit} bytes")
            };
            return Err(Error::new(
                413,
                "too_large",
                format!("This organization's per-file limit is {size}."),
            ));
        }
    }
    // Reuse a nonce only for a byte-for-byte identical retry, even after a crash.
    let saved = vault
        .attempt(
            "file",
            &meta.idempotency_key,
            &digest,
            Some(&json!([
                B64.encode(crypto::random::<32>()?),
                B64.encode(crypto::random::<24>()?)
            ])),
        )?
        .ok_or_else(crypto::invalid)?;
    let key = Zeroizing::new(crypto::bytes::<32>(
        saved[0].as_str().ok_or_else(crypto::invalid)?,
    )?);
    let nonce = crypto::bytes::<24>(saved[1].as_str().ok_or_else(crypto::invalid)?)?;
    let tag = XChaCha20Poly1305::new((&*key).into())
        .encrypt_inout_detached(&nonce.into(), FILE_AAD, bytes.as_mut_slice().into())
        .map_err(|_| crypto::invalid())?;
    let ciphertext_hash = sha256(&bytes);
    let size_bytes = bytes.len();
    let wire = attachment::Upload {
        filename: MARKER.into(),
        idempotency_key: meta.idempotency_key.clone(),
    };
    let raw = c.raw_upload(&wire, bytes, &ciphertext_hash).await?;
    let info = &raw["attachment"];
    let file = FileKey {
        id: string(info, "id")?.into(),
        filename: meta.filename.clone(),
        mime_type: mime.into(),
        size_bytes,
        sha256: hash,
        ciphertext_hash,
        key: B64.encode(key.as_slice()),
        nonce: B64.encode(nonce),
        tag: B64.encode(tag),
    };
    Ok(json!({"attachment":file.remember(&vault,info)?,"replayed":raw["replayed"]}))
}

pub async fn upload_image(c: &Client, args: Value) -> Result<Value> {
    let bytes = STANDARD
        .decode(string(&args, "data_base64")?)
        .map_err(|_| Error::invalid("image"))?;
    let mime = string(&args, "mime_type")?;
    images::check(&bytes, mime)?;
    upload(
        c,
        &attachment::Upload {
            filename: string(&args, "filename")?.into(),
            idempotency_key: string(&args, "idempotency_key")?.into(),
        },
        mime,
        bytes,
    )
    .await
}

pub async fn download(c: &Client, id: &str, image_only: bool) -> Result<(Value, Vec<u8>)> {
    let mut vault = Vault::open(c)?;
    let file = if let Some(file) = find(&vault, id)? {
        file
    } else {
        // A user may download by ID before listing the inbox, or after recovery.
        let mut record = directory(c, &mut vault, json!({"attachment_id":id})).await?;
        open_message(&mut vault, &mut record["message"], View::File)?;
        find(&vault, id)?.ok_or_else(crypto::invalid)?
    };
    if image_only && (file.mime_type == attachment::BINARY || file.size_bytes > images::MAX_BYTES) {
        return Err(Error::invalid("image"));
    }
    let (info, mut bytes) = c
        .raw_download(id, file.size_bytes, &file.ciphertext_hash)
        .await?;
    // raw_download checked the bytes against the transport header. Match
    // that header to the signed file descriptor before decryption.
    let clear = file.public(&info)?;
    let key = Zeroizing::new(crypto::bytes::<32>(&file.key)?);
    let nonce = crypto::bytes::<24>(&file.nonce)?;
    let tag = crypto::bytes::<16>(&file.tag)?;
    XChaCha20Poly1305::new((&*key).into())
        .decrypt_inout_detached(
            &nonce.into(),
            FILE_AAD,
            bytes.as_mut_slice().into(),
            &tag.into(),
        )
        .map_err(|_| crypto::invalid())?;
    if sha256(&bytes) != file.sha256 {
        return Err(crypto::invalid());
    }
    if file.mime_type != attachment::BINARY {
        images::check(&bytes, &file.mime_type)?
    }
    Ok((clear, bytes))
}

pub async fn image(c: &Client, args: Value) -> Result<Value> {
    let (info, bytes) = download(c, string(&args, "attachment_id")?, true).await?;
    Ok(json!({"attachment":info,"data_base64":STANDARD.encode(bytes)}))
}

#[test]
fn cloud_upload_hint_is_optional_and_bounded() {
    assert_eq!(cloud_upload_limit(&json!({})), 256_000_000);
    let hint = |value: Value| cloud_upload_limit(&json!({"file_limit_bytes":value}));
    for bad in [Value::Null, json!("large"), json!(0), json!(-1), json!(1.5)] {
        assert_eq!(hint(bad), 256_000_000);
    }
    assert_eq!(hint(json!(1_048_576)), 1_048_576);
    assert_eq!(hint(json!(u64::MAX)), attachment::CLOUD_MAX_BYTES);
}
