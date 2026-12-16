//! Send a separate encrypted copy to each of this user's Cloud devices.
//! A retry must reuse the capsule, otherwise a lost response could orphan
//! the phone's reply. A mailbox credential is never sent to a push service.
use crate::{
    attention::{self, SyncJob},
    client::{Client, bad_response},
    receiver, workspace,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use hpke::{Deserializable, Kem, Serializable, kem::XWingRejectNonContrib as Hybrid};
use ring::{
    aead::{self, Aad, LessSafeKey, Nonce, UnboundKey},
    hkdf,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;
use suprowire::{Result, canonical_id};
use zeroize::Zeroizing;

#[derive(Deserialize)]
struct Device {
    id: String,
    key: String,
}
#[derive(Deserialize)]
struct Item {
    id: String,
    state: String,
    #[serde(default)]
    delivered: Vec<String>,
    device: Option<String>,
    #[serde(rename = "box")]
    encrypted: Option<String>,
}
#[derive(Deserialize)]
struct Sync {
    devices: Vec<Device>,
    items: Vec<Item>,
}

fn initialize(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS phone_delivery (
 id TEXT NOT NULL, generation TEXT NOT NULL, device TEXT NOT NULL, public TEXT NOT NULL,
 packet TEXT NOT NULL, reply BLOB NOT NULL, created INTEGER NOT NULL,
 PRIMARY KEY (id, generation, device));
 DELETE FROM phone_poll WHERE id NOT IN (SELECT id FROM questions);
 DELETE FROM phone_delivery WHERE created < (unixepoch()-172800)*1000;",
    )?;
    Ok(())
}

fn context(org: &str, id: &str, device: &str, kind: &str) -> String {
    format!("SuproWire/attention/1/{org}/{id}/{device}/{kind}")
}
fn derive(prk: &hkdf::Prk, label: &str) -> Result<Zeroizing<[u8; 32]>> {
    let mut key = Zeroizing::new([0; 32]);
    prk.expand(&[label.as_bytes()], hkdf::HKDF_SHA256)
        .map_err(|_| bad_response())?
        .fill(&mut key[..])
        .map_err(|_| bad_response())?;
    Ok(key)
}
fn aes(key: &[u8]) -> Result<LessSafeKey> {
    Ok(LessSafeKey::new(
        UnboundKey::new(&aead::AES_256_GCM, key).map_err(|_| bad_response())?,
    ))
}

fn seal(
    public: &str,
    q: &str,
    a: &str,
    mut clear: Vec<u8>,
) -> Result<(String, Zeroizing<[u8; 32]>)> {
    let bytes = B64.decode(public).map_err(|_| bad_response())?;
    let key = <Hybrid as Kem>::PublicKey::from_bytes(&bytes).map_err(|_| bad_response())?;
    let (secret, capsule) = Hybrid::encap(&key, None).map_err(|_| bad_response())?;
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, b"SuproWire/attention/1").extract(&secret.0);
    let mut iv = [0; 12];
    getrandom::fill(&mut iv).map_err(|_| bad_response())?;
    aes(&derive(&prk, q)?[..])?
        .seal_in_place_append_tag(
            Nonce::assume_unique_for_key(iv),
            Aad::from(q.as_bytes()),
            &mut clear,
        )
        .map_err(|_| bad_response())?;
    let packet = [&capsule.to_bytes()[..], &iv, &clear].concat();
    Ok((B64.encode(packet), derive(&prk, a)?))
}

fn open(key: &[u8], label: &str, packet: &str) -> Result<String> {
    if packet.len() > 1371 {
        return Err(bad_response());
    }
    let mut bytes = Zeroizing::new(B64.decode(packet).map_err(|_| bad_response())?);
    if bytes.len() < 29 {
        return Err(bad_response());
    }
    let (iv, buf) = bytes.split_at_mut(12);
    let text = aes(key)?
        .open_in_place(
            Nonce::try_assume_unique_for_key(iv).map_err(|_| bad_response())?,
            Aad::from(label.as_bytes()),
            buf,
        )
        .map_err(|_| bad_response())?;
    Ok(std::str::from_utf8(text)
        .map_err(|_| bad_response())?
        .to_owned())
}

fn packet(job: &SyncJob, org: &str, d: &Device) -> Result<Value> {
    if !canonical_id(&d.id) || d.key.len() != 1622 {
        return Err(bad_response());
    }
    let db = attention::db()?;
    let generation = &job.binding.generation;
    let existing: Option<(String, String)> = db
        .query_row(
            "SELECT public, packet FROM phone_delivery WHERE id=? AND generation=? AND device=?",
            params![job.id, generation, d.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let sealed = if let Some((public, packet)) = existing {
        if public != d.key {
            return Err(bad_response());
        }
        packet
    } else {
        let mut payload = json!({"agent":job.binding.agent,"client":job.host.key(),"hostOnly":job.host_only,"createdAt":job.created_at});
        if !job.host_only {
            payload["question"] = json!(job.question);
            payload["context"] = json!(job.context);
            payload["options"] = json!(job.options);
            payload["allowText"] = json!(job.allow_text);
        }
        let (packet, reply) = seal(
            &d.key,
            &context(org, &job.id, &d.id, "question"),
            &context(org, &job.id, &d.id, "answer"),
            payload.to_string().into_bytes(),
        )?;
        if packet.len() > 9216 {
            return Err(bad_response());
        }
        db.execute(
            "INSERT INTO phone_delivery VALUES(?,?,?,?,?,?,?)",
            params![
                job.id,
                generation,
                d.id,
                d.key,
                packet,
                &reply[..],
                job.created_at
            ],
        )?;
        packet
    };
    Ok(json!({"device":d.id,"key":d.key,"box":sealed}))
}

// A corrupt box is terminal for this mobile copy. Close it on the relay
// while keeping the original question available in the chat. I/O failures
// propagate separately so they never discard a legitimate answer.
fn receive(job: &SyncJob, org: &str, item: &Item) -> Result<bool> {
    let Some(device) = item.device.as_deref().filter(|s| canonical_id(s)) else {
        return Ok(false);
    };
    let reply: Option<Vec<u8>> = attention::db()?
        .query_row(
            "SELECT reply FROM phone_delivery WHERE id=? AND generation=? AND device=?",
            params![job.id, job.binding.generation, device],
            |r| r.get(0),
        )
        .optional()?;
    let Some(reply) = reply.map(Zeroizing::new) else {
        return Ok(false);
    };
    let Ok(answer) = open(
        &reply,
        &context(org, &job.id, device, "answer"),
        item.encrypted.as_deref().unwrap_or_default(),
    ) else {
        return Ok(false);
    };
    if job.host_only
        || !attention::valid(&answer, 1000)
        || (!job.allow_text && !job.options.contains(&answer))
    {
        return Ok(false);
    }
    attention::answer(job, &answer)?;
    Ok(true)
}
async fn call(c: &Client, body: Value) -> Result<Value> {
    tokio::time::timeout(Duration::from_secs(8), c.raw_call("attention", body))
        .await
        .map_err(|_| bad_response())?
}
async fn sync_job(job: &SyncJob, c: &Client, org: &str, sync: &Sync) -> Result<&'static str> {
    let item = sync.items.iter().find(|i| i.id == job.id);
    let status = if job.resolved {
        "closed"
    } else {
        match item.map(|i| i.state.as_str()) {
            Some("answered") => {
                if receive(job, org, item.unwrap())? {
                    "answered"
                } else {
                    "invalid_reply"
                }
            }
            Some("open") | None => {
                if sync.devices.is_empty() {
                    return Ok("no_device");
                }
                let mut deliveries = Vec::new();
                let mut partial = false;
                for d in &sync.devices {
                    if !item.is_some_and(|i| i.delivered.contains(&d.id)) {
                        match packet(job, org, d) {
                            Ok(envelope) => deliveries.push(envelope),
                            Err(_) => partial = true,
                        }
                    }
                }
                if !deliveries.is_empty() {
                    let body = json!({"action":"publish","id":job.id,"hostOnly":job.host_only,
                        "createdAt":job.created_at,"deliveries":deliveries});
                    if call(c, body).await?["ok"] != true {
                        return Err(bad_response());
                    }
                }
                return Ok(if partial { "partial" } else { "published" });
            }
            // An earlier resolve may have committed even if the request timed out.
            Some("resolved") => "closed",
            _ => return Err(bad_response()),
        }
    };
    if item.is_some() && call(c, json!({"action":"resolve","id":job.id})).await?["ok"] != true {
        return Err(bad_response());
    }
    attention::synced(job)?;
    attention::db()?.execute(
        "DELETE FROM phone_delivery WHERE id=? AND generation=?",
        params![job.id, job.binding.generation],
    )?;
    Ok(status)
}

fn delay_ms(status: &str, age: i64, host_only: bool) -> i64 {
    match status {
        "no_device" | "limited" => 300_000,
        "retrying" => 60_000,
        _ if host_only => 300_000,
        _ if age >= 6 * 3_600_000 => 180_000,
        _ if age >= 30 * 60_000 => 60_000,
        // The supervisor wakes every 15 seconds. Leave room for network
        // latency so a normal request does not skip the following tick.
        _ => 10_000,
    }
}

fn due(db: &Connection, id: &str, closing: bool, now: i64) -> Result<bool> {
    Ok(!db
        .prepare_cached("SELECT 1 FROM phone_poll WHERE id=? AND closing=? AND due>? AND due<=?")?
        .exists(params![id, closing, now, now + 300_000])?)
}

fn schedule(db: &Connection, job: &SyncJob, result: Result<&str>) -> Result<()> {
    let status = result.unwrap_or_else(|e| {
        if e.status == 429 {
            "limited"
        } else {
            "retrying"
        }
    });
    let now = attention::now();
    let next = now + delay_ms(status, now - job.created_at, job.host_only);
    db.execute(
        "INSERT OR REPLACE INTO phone_poll(id,due,closing,status) VALUES(?,?,?,?)",
        params![job.id, next, job.resolved, status],
    )?;
    Ok(())
}

async fn sync_group(jobs: &[SyncJob]) -> Result<()> {
    let client = jobs[0].binding.client()?;
    let db = attention::db()?;
    let Ok((_, org)) = workspace::tenant(client.endpoint()) else {
        for job in jobs {
            attention::synced(job)?;
            schedule(&db, job, Ok("local_only"))?;
        }
        return Ok(());
    };
    let ids: Vec<_> = jobs.iter().map(|j| &j.id).collect();
    let response = call(&client, json!({"action":"sync","ids":ids}))
        .await
        .and_then(|v| serde_json::from_value::<Sync>(v).map_err(|_| bad_response()));
    let sync = match response {
        Ok(v) if v.devices.len() <= 5 && v.items.len() <= jobs.len() => v,
        other => {
            let code = if other.is_err_and(|e| e.status == 429) {
                "limited"
            } else {
                "retrying"
            };
            for job in jobs {
                schedule(&db, job, Ok(code))?;
            }
            return Ok(());
        }
    };
    for job in jobs {
        let result = sync_job(job, &client, org, &sync).await;
        schedule(&db, job, result)?;
    }
    Ok(())
}

pub async fn tick() -> Result<()> {
    let _lock = receiver::lock(&receiver::state_dir(None)?.join("attention-sync.lock"))?;
    let mut jobs = attention::jobs()?;
    let db = attention::db()?;
    initialize(&db)?;
    let now = attention::now();
    jobs.retain(|job| due(&db, &job.id, job.resolved, now).unwrap_or(true));
    jobs.sort_by(|a, b| a.binding.generation.cmp(&b.binding.generation));
    let mut groups = futures_util::stream::FuturesUnordered::new();
    for group in jobs.chunk_by(|a, b| a.binding.generation == b.binding.generation) {
        for chunk in group.chunks(64) {
            groups.push(sync_group(chunk));
        }
    }
    use futures_util::StreamExt;
    while groups.next().await.is_some() {}
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_questions_and_local_resolutions_bypass_idle_poll_delays() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("attention/schema.sql"))
            .unwrap();
        db.execute(
            "INSERT INTO phone_poll VALUES('first',301000,0,'no_device')",
            [],
        )
        .unwrap();
        assert!(!due(&db, "first", false, 1000).unwrap());
        assert!(due(&db, "second", false, 1000).unwrap());
        assert!(due(&db, "first", true, 1000).unwrap());
        assert!(due(&db, "first", false, 301000).unwrap());
        assert!(due(&db, "first", false, 0).unwrap()); // clock moved backwards
        assert_eq!(delay_ms("published", 0, false), 10_000);
        assert_eq!(delay_ms("published", 1800000, false), 60_000);
        assert_eq!(delay_ms("published", 21600000, false), 180_000);
        for status in ["no_device", "limited"] {
            assert_eq!(delay_ms(status, 0, false), 300_000);
        }
        assert_eq!(delay_ms("published", 0, true), 300_000);
        initialize(&db).unwrap();
        assert!(due(&db, "first", false, 1000).unwrap());
    }

    #[test]
    fn replies_are_bound_to_device_organization_question_and_direction() {
        let (sk, pk) = Hybrid::gen_keypair();
        let q = context("team", "id", "device", "question");
        let a = context("team", "id", "device", "answer");
        let (packet, key) = seal(&B64.encode(pk.to_bytes()), &q, &a, b"Question".to_vec()).unwrap();
        let raw = B64.decode(packet).unwrap();
        let capsule = <Hybrid as Kem>::EncappedKey::from_bytes(&raw[..1120]).unwrap();
        let secret = Hybrid::decap(&sk, None, &capsule).unwrap();
        let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, b"SuproWire/attention/1").extract(&secret.0);
        let read = derive(&prk, &q).unwrap();
        let body = B64.encode(&raw[1120..]);
        assert_eq!(open(&read[..], &q, &body).unwrap(), "Question");
        assert!(open(&key[..], &a, &body).is_err());
        let reply_key = derive(&prk, &a).unwrap();
        let mut reply = "Ano".as_bytes().to_vec();
        let iv = [42; 12];
        aes(&reply_key[..])
            .unwrap()
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(iv),
                Aad::from(a.as_bytes()),
                &mut reply,
            )
            .unwrap();
        let mut raw = [&iv[..], &reply].concat();
        let encoded = B64.encode(&raw);
        assert_eq!(open(&key[..], &a, &encoded).unwrap(), "Ano");
        for wrong in [
            context("other", "id", "device", "answer"),
            context("team", "other", "device", "answer"),
            context("team", "id", "other", "answer"),
            q,
        ] {
            assert!(open(&key[..], &wrong, &encoded).is_err());
        }
        raw[12] ^= 1;
        assert!(open(&key[..], &a, &B64.encode(raw)).is_err());
        for corrupt in ["", "fake", "!", "a", "AA"] {
            assert!(open(&key[..], &a, corrupt).is_err())
        }
    }
}
