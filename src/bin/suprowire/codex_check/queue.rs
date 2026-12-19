//! Remove only an acknowledged, unchanged notice submitted by this receiver.
use super::{QueueClient, timeout};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, path::Path, time::Duration};
use suprowire::canonical_id;

/// True for a confirmed removal, false if the notice is gone or changed.
/// A failed check or an ambiguous RPC outcome must never select another item.
pub async fn remove_notice(
    program: &Path,
    session: &str,
    submission: &str,
    digest: &[u8],
) -> Option<bool> {
    if !canonical_id(session) || !canonical_id(submission) || digest.len() != 32 {
        return Some(false);
    }
    timeout(Duration::from_secs(20), async {
        let mut rpc = QueueClient::open(program).await?;
        let removed = remove(&mut rpc, session, submission, digest).await;
        rpc.close().await;
        removed
    })
    .await
    .ok()?
}

pub(super) fn original(item: &Value, submission: &str, digest: &[u8]) -> bool {
    let Some(client) = item["clientUserMessageId"].as_str() else {
        return false;
    };
    let Some(text) = item["input"][0]["text"].as_str() else {
        return false;
    };
    // Match the exact CLI payload. In particular, an edit can preserve both
    // the submission ID and the visible text while adding user context.
    canonical_id(client)
        && !text.is_empty()
        && &Sha256::digest(text.as_bytes())[..] == digest
        && item
            == &json!({
                "id":submission, "clientUserMessageId":client,
                "input":[{"type":"text", "text":text, "text_elements":[]}],
                "responsesapiClientMetadata":null
            })
}

async fn page(
    rpc: &mut QueueClient,
    session: &str,
    cursor: Option<&str>,
) -> Option<(Vec<Value>, Option<String>)> {
    let mut result = rpc
        .request(
            "thread/queue/list",
            json!({"threadId":session,"cursor":cursor}),
        )
        .await?;
    if result.get("threadId").is_some_and(|id| id != session) {
        return None;
    }
    let next = match result.get("nextCursor")? {
        Value::Null => None,
        Value::String(s) if !s.is_empty() && s.len() <= 1024 => Some(s.clone()),
        _ => return None,
    };
    let Value::Array(data) = result["data"].take() else {
        return None;
    };
    Some((data, next))
}

pub(super) async fn remove(
    rpc: &mut QueueClient,
    session: &str,
    submission: &str,
    digest: &[u8],
) -> Option<bool> {
    let mut cursor = None;
    let mut cursors = HashSet::new();
    let mut ids = HashSet::new();
    let mut found = None;
    loop {
        let (items, next) = page(rpc, session, cursor.as_deref()).await?;
        let mut matched = false;
        for item in &items {
            let id = item["id"].as_str()?;
            if !canonical_id(id) || ids.len() >= 8192 || !ids.insert(id.to_owned()) {
                return None;
            }
            if id == submission {
                if !original(item, submission, digest) {
                    return Some(false);
                }
                matched = true;
            }
        }
        if matched {
            found = Some((cursor.clone(), next.clone(), items));
        }
        let Some(next) = next else { break };
        if cursors.len() >= 32 || !cursors.insert(next.clone()) {
            return None;
        }
        cursor = Some(next);
    }
    let Some((cursor, next, original_page)) = found else {
        return Some(false);
    };
    // Codex exposes no conditional delete. Re-read the exact page right
    // before deletion and abandon cleanup if the entry moved or was edited.
    let (fresh, fresh_next) = page(rpc, session, cursor.as_deref()).await?;
    if fresh_next != next || fresh.iter().filter(|item| item["id"] == submission).count() > 1 {
        return None;
    }
    if fresh != original_page {
        return Some(false);
    }
    rpc.request(
        "thread/queue/delete",
        json!({"threadId":session,"queuedSubmissionId":submission}),
    )
    .await?["deleted"]
        .as_bool()
}
