//! A project chat borrows one local sender for a conversation. Bind the
//! return path before network I/O so a fast reply can beat the send receipt.
use super::{Binding, Host, SELECT_ALL, bad_response, current, db, not_paired, projects::Scope};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::path::Path;
use suprowire::{Address, Error, Result, canonical_id, sha256};
use uuid::Uuid;

pub struct Sender {
    pub binding: Binding,
    work: Option<(Host, String)>,
}

fn denied() -> Error {
    Error::local(
        "wrong_chat",
        "This conversation does not belong to this chat.",
    )
}

pub(crate) fn by_generation(conn: &Connection, generation: &str) -> Result<Binding> {
    let binding = conn
        .query_row(
            &format!("{SELECT_ALL} WHERE generation=? AND generation IN active_receivers"),
            [generation],
            Binding::row,
        )
        .optional()?
        .ok_or_else(denied)?;
    if binding.session.is_empty()
        && let Some(parent) = super::automatic::return_parent(&binding)?
        && !conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM bindings WHERE generation=? AND generation IN active_receivers
                AND session IS NOT NULL AND origin=? AND namespace_id=?)",
            params![parent, binding.origin, binding.namespace_id],
            |r| r.get::<_,bool>(0),
        )?
    {
        return Err(denied());
    }
    Ok(binding)
}

/// Look up the destination from the local notice. A message UUID supplied
/// by another chat or extracted from the body is never sufficient.
pub fn notice(host: Host, meta: Option<&str>, id: &str) -> Result<(Binding, String)> {
    let session = host.session(meta)?;
    let conn = db()?;
    // Unverified mail never creates a notice. A miss cannot tell us whether
    // this reference was withheld, belongs elsewhere or even exists. Give
    // the same guidance in every case without inspecting another mailbox.
    let (generation, mid) = super::notice::lookup(&conn, host, &session, id)?.ok_or_else(|| {
        Error::local(
            "wrong_chat",
            "No verified notice matches this reference in this chat. Withheld messages have no notice. \
             Check 'suprowire status' for withheld_reasons in the paired chat. \
             Verify changed fingerprints independently.",
        )
    })?;
    Ok((by_generation(&conn, &generation)?, mid))
}

pub(super) fn missing_sender(reason: &str) -> Error {
    Error::local(
        "no_project_sender",
        format!(
            "{reason} Run 'suprowire status --diagnostic' here to check same_project \
                 and has_owner_profile."
        ),
    )
}

pub(super) fn project_sender(
    conn: &Connection,
    host: Host,
    from: Option<&str>,
    to: Option<&str>,
    origin: Option<&str>,
    root: Option<&Path>,
) -> Result<Binding> {
    let target = to.and_then(Address::parse);
    let namespace = target.map(|a| a.namespace);
    let owner = target
        .map(|a| a.owner)
        .or_else(|| to?.split_once(':').map(|(owner, _)| owner));
    if from.is_some_and(|s| Address::parse(s).is_none()) {
        return Err(Error::invalid("full sender address"));
    }
    let scope = Scope::selected(conn, root)?;
    let candidates = conn
        .prepare(&format!(
            "{SELECT_ALL}
        WHERE generation IN (SELECT value FROM json_each(?1)) AND generation IN active_receivers
        AND (?2 IS NULL OR agent=?2) AND (?3 IS NULL OR namespace=?3)
        AND (?4 IS NULL OR agent<>?4)
        AND (?5 IS NULL OR agent GLOB ?5||'/*' OR visibility IS NOT 'private') AND (?6 IS NULL OR origin=?6) ORDER BY agent,origin"
        ))?
        .query_map(
            params![scope.generations(), from, namespace, to, owner,origin],
            Binding::row,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    // A legacy cross-workspace profile may service its old threads and
    // retries, but must never become the source of a new conversation.
    // A bare agent name may also denote a different owner's contact.
    // Preserve sender selection when several main chats could resolve it.
    let multiple = candidates
        .iter()
        .filter(|b| !b.session.is_empty())
        .nth(1)
        .is_some();
    let mut eligible = Vec::new();
    for candidate in candidates {
        if from.is_none()
            && to.is_some_and(|s| {
                (!multiple || !suprowire::name(s))
                    && super::automatic::matches_contact(&candidate.agent, s)
            })
        {
            continue;
        }
        if candidate.session.is_empty() {
            if super::automatic::source_workspace(&candidate)?.is_some() {
                continue;
            }
            if let Some(parent) = super::automatic::return_parent(&candidate)? {
                // A reply peer never competes for contacts or for a different
                // recipient. Losing the original project removes its authority.
                let Some(to) = to else { continue };
                if !scope.contains(parent)
                    || !by_generation(conn, parent).is_ok_and(|b| {
                        !b.session.is_empty()
                            && b.origin == candidate.origin
                            && super::automatic::matches_contact(&b.agent, to)
                    })
                {
                    continue;
                }
            }
        }
        eligible.push(candidate);
    }
    let candidates = eligible;
    // Host, reply-only and checkout preferences must never break a tie
    // between different organizations with an identical workspace name.
    if candidates.iter().enumerate().any(|(i, a)| {
        candidates[..i]
            .iter()
            .any(|b| a.namespace == b.namespace && a.origin != b.origin)
    }) {
        let options = candidates
            .iter()
            .map(|b| format!("{} ({})", b.agent, crate::cutover::endpoint(&b.origin)))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(Error::local(
            "ambiguous_sender",
            format!("Choose the organization with server. Available senders: {options}"),
        ));
    }
    select_sender(candidates, host, &scope, target)
}

pub(super) async fn check_return_target(
    conn: &Connection,
    sender: &Binding,
    to: Option<&str>,
) -> Result<()> {
    if let Some(short) = to.filter(|s| suprowire::name(s))
        && sender.session.is_empty()
        && let Some(parent) = super::automatic::return_parent(sender)?
    {
        let pairing = by_generation(conn, parent)?;
        super::automatic::check_short_name(&pairing, short).await?;
    }
    Ok(())
}

fn select_sender(
    mut candidates: Vec<Binding>,
    host: Host,
    scope: &Scope,
    target: Option<Address<'_>>,
) -> Result<Binding> {
    // A main chat in another app must not replace this app's existing
    // reply-only sender when the two checkouts start sharing a repository.
    if candidates.iter().any(|b| b.host == host) {
        candidates.retain(|b| b.host == host);
    }
    if candidates.iter().any(|b| !b.session.is_empty()) {
        candidates.retain(|b| !b.session.is_empty());
    }
    // Break ties in favor of a sender from the current checkout.
    if candidates.iter().any(|b| scope.local(&b.generation)) {
        candidates.retain(|b| scope.local(&b.generation));
    }
    // With an exact personal recipient, equivalent senders from the same
    // account are ordered by canonical address. Never choose between accounts.
    if let Some(target) = target
        && let Some(first) = candidates.first()
        && candidates.iter().all(|b| {
            b.origin == first.origin
                && b.namespace_id == first.namespace_id
                && Address::parse(&b.agent).is_some_and(|a| a.owner == target.owner)
        })
    {
        candidates.truncate(1);
    }
    match candidates.len() {
        0 => Err(missing_sender(
            "No matching sender in this repository or directory. Listing contacts does not create a sender.",
        )),
        1 => Ok(candidates.pop().unwrap()),
        _ => Err(Error::local(
            "ambiguous_sender",
            format!(
                "Choose the sender with from. Available addresses: {}.",
                candidates
                    .iter()
                    .map(|b| b.agent.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        )),
    }
}

fn cloud(binding: &Binding) -> bool {
    crate::workspace::tenant(&crate::cutover::endpoint(&binding.origin)).is_ok()
}

// An unpaired work chat borrows a real main chat in its repository. Never
// let an installed destination owner or a prior return route stand in for it.
fn cloud_project(
    conn: &Connection,
    host: Host,
    target: Address<'_>,
    origin: Option<&str>,
    root: Option<&Path>,
) -> Result<Option<Binding>> {
    let scope = Scope::selected(conn, root)?;
    let mut candidates = conn
        .prepare(&format!(
            "{SELECT_ALL}
         WHERE generation IN (SELECT value FROM json_each(?1)) AND generation IN active_receivers
           AND session IS NOT NULL AND agent GLOB ?2||'/*'
           AND (?3 IS NULL OR origin=?3) ORDER BY agent,origin"
        ))?
        .query_map(
            params![scope.generations(), target.owner, origin],
            Binding::row,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    candidates.retain(cloud);
    let Some(first) = candidates.first() else {
        return Ok(None);
    };
    if candidates.iter().any(|b| b.origin != first.origin) {
        return Err(Error::local(
            "ambiguous_account",
            "Several organizations can send to your own addresses. Select one with --server.",
        ));
    }
    if candidates.iter().any(|b| b.namespace == target.namespace) {
        // A main pairing already in the destination can send normally.
        return Ok(None);
    }
    let selected = select_sender(candidates, host, &scope, None)?;
    if origin.is_none() {
        super::unique_origin(conn, &selected.namespace)?;
    }
    Ok(Some(selected))
}

fn direct_source(
    conn: &Connection,
    host: Host,
    paired: Option<&Binding>,
    from: Option<&str>,
    target: Address<'_>,
    origin: Option<&str>,
    root: Option<&Path>,
) -> Result<Option<Binding>> {
    // A selector can narrow project candidates. It cannot transfer this
    // pairing's identity to a lookalike address in another Cloud tenant.
    if let (Some(chat), Some(other)) = (paired, origin)
        && chat.origin != other
        && chat.namespace != target.namespace
        && cloud(chat)
        && crate::workspace::tenant(&crate::cutover::endpoint(other)).is_ok()
    {
        return Err(denied());
    }
    let paired = paired.filter(|b| origin.is_none_or(|o| o == b.origin));
    let source = if let Some(chat) = paired.filter(|b| cloud(b) && b.namespace != target.namespace)
    {
        if from.is_some_and(|s| s != chat.agent) {
            return Err(missing_sender(
                "Use this chat's paired address as the source.",
            ));
        }
        if !conn
            .prepare("SELECT 1 FROM active_receivers WHERE generation=?")?
            .exists([&chat.generation])?
            || (from.is_some() && !Scope::selected(conn, root)?.contains(&chat.generation))
        {
            return Err(missing_sender(
                "No authorized sender for this recipient in this project.",
            ));
        }
        chat.clone()
    } else if let Some(address) = from.and_then(Address::parse)
        && address.namespace != target.namespace
    {
        if paired.is_some() {
            return Err(missing_sender(
                "Use this chat's paired address as the source.",
            ));
        }
        let source = project_sender(conn, host, from, None, origin, root)?;
        if source.session.is_empty() {
            return Err(missing_sender(
                "Use a paired project chat as the source, not a reply-only address.",
            ));
        }
        if !cloud(&source) {
            return Err(missing_sender(
                "Cross-workspace sending requires a Cloud source.",
            ));
        }
        source
    } else if paired.is_none()
        && from.is_none()
        && let Some(chat) = cloud_project(conn, host, target, origin, root)?
    {
        chat
    } else {
        return Ok(None);
    };
    if !Address::parse(&source.agent)
        .is_some_and(|a| a.owner == target.owner && a.namespace == source.namespace)
    {
        return Err(missing_sender(
            "Cross-workspace sending is limited to your own agents.",
        ));
    }
    if origin.is_none() {
        check_target_origin(conn, target, &source.origin)?;
    }
    if conn
        .prepare("SELECT 1 FROM accounts WHERE origin=? AND namespace=? AND username<>?")?
        .exists(params![source.origin, target.namespace, target.owner])?
    {
        return Err(super::wrong_identity());
    }
    if crate::cloud::device::sender(&source.origin, &source.agent)?.is_some() {
        return Ok(Some(source));
    }
    let source_id = conn
        .query_row(
            "SELECT namespace_id,owner FROM accounts
             WHERE origin=? AND namespace=? AND username=? AND owner IS NOT NULL",
            params![source.origin, source.namespace, target.owner],
            |r| Ok((r.get::<_, Option<i64>>(0)?,r.get::<_,String>(1)?)),
        )
        .optional()?
        .filter(|(_,path)|!crate::cloud::device::address_profile(Path::new(path)))
        .map(|(id,_)|id)
        .ok_or_else(|| {
            missing_sender(&format!(
                "Connect the owner profile for source workspace {0} on this device or run `suprowire cloud authorize {0}` for send-only access.",
                source.namespace
            ))
        })?;
    if source_id
        .zip(source.namespace_id)
        .is_some_and(|(a, b)| a != b)
    {
        return Err(missing_sender(&format!(
            "The source workspace IDs for {} disagree. Run 'suprowire status' to sync.",
            source.namespace
        )));
    }
    Ok(Some(source))
}

fn check_target_origin(conn: &Connection, target: Address<'_>, source: &str) -> Result<()> {
    if super::unique_origin(conn, target.namespace)?.is_some_and(|url| url != source) {
        return Err(Error::local(
            "ambiguous_account",
            "This workspace is configured on a different server. Select the organization from 'suprowire status --diagnostic' with --server.",
        ));
    }
    Ok(())
}

// Legacy cross-workspace sends used a private mailbox in the destination.
pub(super) fn uses_source(binding: &Binding, source: &Binding, to: Option<&str>) -> Result<bool> {
    Ok(binding.session.is_empty()
        && binding.origin == source.origin
        && to.and_then(Address::parse).is_some_and(|target| {
            target.namespace == binding.namespace
                && Address::parse(&source.agent).is_some_and(|a| a.owner == target.owner)
                && Address::parse(&binding.agent).is_some_and(|a| a.owner == target.owner)
        })
        && super::automatic::source_workspace(binding)? == Some(&source.namespace))
}

fn sent_to(conn: &Connection, host: Host, session: &str, to: &str) -> Result<Option<String>> {
    if !suprowire::recipient(to) {
        return Err(Error::invalid("recipient"));
    }
    let mut stmt = conn.prepare(
        "SELECT s.mid,s.recipient,s.generation FROM work_sent s
        JOIN work_routes w USING(generation,tid)
        WHERE w.host=? AND w.session=? AND w.generation IN (SELECT value FROM json_each(?))
        ORDER BY s.seq DESC",
    )?;
    let mut rows = stmt.query(params![
        host.key(),
        session,
        Scope::current(conn)?.generations()
    ])?;
    let mut found: Option<(String, String, String)> = None;
    while let Some(row) = rows.next()? {
        let address = row.get::<_, String>(1)?;
        let generation = row.get::<_, String>(2)?;
        let a = Address::parse(&address).ok_or_else(bad_response)?;
        if address == to || a.agent == to || to.split_once(':') == Some((a.owner, a.agent)) {
            if let Some((_, prior, source)) = &found {
                if prior != &address || source != &generation {
                    return Err(Error::local(
                        "ambiguous_recipient",
                        "Several conversations match. Use the original message ID.",
                    ));
                }
            } else {
                found = Some((row.get(0)?, address, generation));
            }
        }
    }
    Ok(found.map(|f| f.0))
}

// A retry follows the original route across changes of the preferred
// account or main pairing. A retired sender cannot be silently replaced.
fn retry_sender(
    conn: &Connection,
    host: Host,
    session: &str,
    from: Option<&str>,
    to: Option<&str>,
    key: &Value,
    root: Option<&Path>,
) -> Result<Option<Sender>> {
    let key = key
        .as_str()
        .ok_or_else(|| Error::invalid("idempotency_key"))?;
    suprowire::attachment::key(key)?;
    let Some(generation) = conn
        .query_row(
            "SELECT generation FROM send_sources WHERE host=? AND session=? AND request_key=?",
            params![host.key(), session, sha256(key)],
            |r| r.get::<_, String>(0),
        )
        .optional()?
    else {
        return Ok(None);
    };
    let binding = by_generation(conn, &generation)?;
    let direct = binding.host == host && binding.session == session;
    if !direct && !Scope::selected(conn, root)?.contains(&generation) {
        return Err(denied());
    }
    if let Some(from) = from.filter(|s| *s != binding.agent) {
        // The original private route must still be active. Its authorizing
        // chat may have moved or disconnected since the first attempt.
        let source = conn
            .query_row(
                &format!("{SELECT_ALL} WHERE origin=? AND agent=?"),
                params![binding.origin, from],
                Binding::row,
            )
            .optional()?
            .ok_or_else(denied)?;
        if !uses_source(&binding, &source, to)? {
            return Err(denied());
        }
    }
    Ok(Some(Sender {
        binding,
        work: (!direct).then(|| (host, session.into())),
    }))
}

pub async fn resolve(
    host: Host,
    meta: Option<&str>,
    tool: &str,
    args: &mut Value,
) -> Result<Sender> {
    resolve_at(host, meta, tool, args, None).await
}

pub(super) async fn resolve_at(
    host: Host,
    meta: Option<&str>,
    tool: &str,
    args: &mut Value,
    root: Option<&Path>,
) -> Result<Sender> {
    if tool == "resolve"
        && let Some(id) = args["message_id"].as_str()
        && canonical_id(id)
        && let Ok((binding, _)) = notice(host, meta, id)
    {
        return Ok(Sender {
            binding,
            work: None,
        });
    }
    if matches!(tool, "suprowire_incoming" | "suprowire_respond") {
        let id = args["message_id"]
            .as_str()
            .ok_or_else(|| Error::invalid("message ID"))?;
        let (binding, mid) = notice(host, meta, id)?;
        args["message_id"] = json!(mid);
        let session = host.session(meta)?;
        let direct = binding.host == host && binding.session == session;
        return Ok(Sender {
            binding,
            work: (!direct).then_some((host, session)),
        });
    }
    let session = host.session(meta)?;
    // A selector can only narrow local candidates. Never send it over the wire,
    // use it as a new network destination, or retarget an existing conversation.
    let server = args
        .as_object_mut()
        .and_then(|v| v.remove("server"))
        .map(|s| crate::cutover::setup_origin(s.as_str().ok_or_else(|| Error::invalid("server"))?))
        .transpose()?;
    let origin = server.as_deref();
    if origin.is_some()
        && !matches!(
            tool,
            "suprowire_send"
                | "suprowire_identity"
                | "suprowire_upload_file"
                | "suprowire_upload_image"
        )
    {
        return Err(Error::invalid("server"));
    }
    let from = args.as_object_mut().and_then(|v| v.remove("from"));
    let from = from
        .as_ref()
        .map(|s| s.as_str().ok_or_else(|| Error::invalid("sender")))
        .transpose()?;
    let paired = match current(host, meta) {
        Ok(b) => Some(b),
        Err(e) if e.code == "not_paired" => None,
        Err(e) => return Err(e),
    };
    let conn = db()?;
    // Replies and receipts stay with the original conversation, including
    // when the work chat has since acquired a different mailbox.
    if tool == "suprowire_delivery"
        && let Some(to) = args["to"].as_str()
        && paired.as_ref().is_none_or(|b| {
            Address::parse(to).is_some_and(|target| target.namespace != b.namespace)
        })
    {
        if args.get("message_id").is_some() {
            return Err(Error::invalid("message ID or recipient"));
        }
        let prior = sent_to(&conn, host, &session, to)?;
        let direct = paired.as_ref().filter(|b| {
            cloud(b)
                && Address::parse(&b.agent)
                    .zip(Address::parse(to))
                    .is_some_and(|(agent, target)| agent.owner == target.owner)
        });
        if let Some(mid) = prior {
            // Different mailboxes do not share a comparable send history.
            // Never substitute a receipt from a later pairing of this chat.
            if let Some(chat) = direct
                && conn
                    .prepare(
                        "SELECT 1 FROM send_sources WHERE host=? AND session=? AND generation=?",
                    )?
                    .exists(params![host.key(), session, chat.generation])?
            {
                return Err(Error::local(
                    "ambiguous_recipient",
                    "Several conversations match. Use the original message ID.",
                ));
            }
            *args = json!({"message_id":mid});
        } else if direct.is_none() {
            return Err(denied());
        }
    }
    if matches!(
        tool,
        "suprowire_thread"
            | "suprowire_reply"
            | "suprowire_delivery"
            | "suprowire_get_file"
            | "suprowire_get_image"
    ) {
        let (tid, mid, file) = match tool {
            "suprowire_thread" | "suprowire_reply" => (args["thread_id"].as_str(), None, None),
            "suprowire_delivery" => (None, args["message_id"].as_str(), None),
            _ => (None, None, args["attachment_id"].as_str()),
        };
        let generation = conn
            .query_row(
                "SELECT w.generation FROM work_routes w
             WHERE w.host=? AND w.session=? AND w.generation IN (SELECT value FROM json_each(?))
             AND (w.tid=? OR EXISTS
                (SELECT 1 FROM work_sent s
                 WHERE s.generation=w.generation AND s.tid=w.tid AND s.mid=?)
                 OR EXISTS (SELECT 1 FROM work_received f
                 WHERE f.generation=w.generation AND f.tid=w.tid AND f.id=?))",
                params![
                    host.key(),
                    session,
                    Scope::selected(&conn, root)?.generations(),
                    tid,
                    mid,
                    file
                ],
                |r| r.get::<_, String>(0),
            )
            .optional()?;
        if let Some(generation) = generation {
            return Ok(Sender {
                binding: by_generation(&conn, &generation)?,
                work: Some((host, session)),
            });
        }
        if paired.is_none() {
            return Err(denied());
        }
    }
    let sending = tool == "suprowire_send";
    let targeted_upload = matches!(tool, "suprowire_upload_image" | "suprowire_upload_file")
        && args.get("to").is_some();
    let to = args["to"].as_str();
    if (sending || targeted_upload) && !to.is_some_and(suprowire::recipient) {
        return Err(Error::invalid("recipient"));
    }
    if sending
        && let Some(key) = args.get("idempotency_key")
        && let Some(sender) = retry_sender(&conn, host, &session, from, to, key, root)?
    {
        if origin.is_some_and(|o| o != sender.binding.origin) {
            return Err(denied());
        }
        return Ok(sender);
    }
    if (sending || targeted_upload)
        && let Some(target) = to.and_then(Address::parse)
        && let Some(binding) =
            direct_source(&conn, host, paired.as_ref(), from, target, origin, root)?
    {
        let direct = binding.host == host && binding.session == session;
        return Ok(Sender {
            binding,
            work: (!direct).then_some((host, session)),
        });
    }
    let project_tool = matches!(
        tool,
        "suprowire_identity"
            | "suprowire_send"
            | "suprowire_upload_image"
            | "suprowire_upload_file"
    );
    let requested = to
        .and_then(Address::parse)
        .or_else(|| from.and_then(Address::parse));
    if let Some(binding) = &paired
        && !(project_tool && requested.is_some_and(|a| a.namespace != binding.namespace))
    {
        if from.is_some_and(|s| s != binding.agent) || origin.is_some_and(|o| o != binding.origin) {
            return Err(denied());
        }
        return Ok(Sender {
            binding: binding.clone(),
            work: None,
        });
    }
    if !project_tool {
        return Err(not_paired());
    }
    let origin = if origin.is_none()
        && let Some(chat) = paired.as_ref().filter(|b| cloud(b))
        && let Some(target) = requested
    {
        check_target_origin(&conn, target, &chat.origin)?;
        Some(chat.origin.as_str())
    } else {
        origin
    };
    let automatic = (sending || targeted_upload) && from.is_none();
    let attached = args
        .get("attachment_ids")
        .is_some_and(|ids| ids.as_array().is_none_or(|a| !a.is_empty()));
    let binding = match project_sender(&conn, host, from, to, origin, root) {
        Err(e) if e.code == "no_project_sender" && automatic => {
            if attached {
                // A new sender cannot own a previously uploaded attachment.
                return Err(denied());
            }
            super::automatic::sender(
                host,
                to.ok_or_else(|| Error::invalid("recipient"))?,
                origin,
                root,
            )
            .await?
        }
        result => {
            let binding = result?;
            check_return_target(&conn, &binding, to).await?;
            binding
        }
    };
    Ok(Sender {
        binding,
        work: Some((host, session)),
    })
}

impl Sender {
    pub fn uploaded(&self, result: &Value) -> Result<()> {
        if let Some((host, session)) = &self.work {
            let id = result["attachment"]["id"]
                .as_str()
                .filter(|s| canonical_id(s))
                .ok_or_else(bad_response)?;
            db()?.execute(
                "INSERT OR IGNORE INTO work_files VALUES(?,?,?,?)",
                params![self.binding.generation, host.key(), session, id],
            )?;
        }
        Ok(())
    }

    pub fn prepare(&self, tool: &str, args: &mut Value) -> Result<()> {
        if self.work.is_none() && tool != "suprowire_send" {
            return Ok(());
        }
        let generation = &self.binding.generation;
        let mut conn = db()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        // A disconnect can win while a short name or a key is being resolved.
        if let Err(e) = by_generation(&tx, generation) {
            // The receiver may have learned about the retirement after
            // sender selection and already removed the local return route.
            if e.code == "wrong_chat"
                && self.binding.session.is_empty()
                && super::automatic::return_parent(&self.binding)?.is_some()
            {
                return Err(crate::client::retired_project_return());
            }
            return Err(e);
        }
        let (host, session) = self
            .work
            .as_ref()
            .map(|(h, s)| (*h, s))
            .unwrap_or((self.binding.host, &self.binding.session));
        if self.work.is_some()
            && let Some(ids) = args["attachment_ids"].as_array()
        {
            let mut owned = tx.prepare(
                "SELECT 1 FROM work_files WHERE generation=? AND host=? AND session=? AND id=?",
            )?;
            for id in ids {
                if !owned.exists(params![generation, host.key(), session, id.as_str()])? {
                    return Err(denied());
                }
            }
        }
        if tool == "suprowire_send" {
            let key = args["idempotency_key"]
                .as_str()
                .ok_or_else(|| Error::invalid("idempotency_key"))?;
            suprowire::attachment::key(key)?;
            let hash = sha256(key);
            if tx.execute(
                "INSERT INTO send_sources VALUES(?,?,?,?) ON CONFLICT(host,session,request_key)
                 DO UPDATE SET generation=excluded.generation WHERE generation=excluded.generation",
                params![host.key(), session, hash, generation],
            )? != 1
            {
                return Err(denied());
            }
            if self.work.is_none() {
                tx.commit()?;
                return Ok(());
            }
            tx.execute(
                "INSERT INTO work_routes(generation,host,session,request_key,return_id)
                 VALUES(?,?,?,?,?) ON CONFLICT(generation,request_key) DO NOTHING",
                params![
                    generation,
                    host.key(),
                    session,
                    hash,
                    Uuid::new_v4().to_string()
                ],
            )?;
            let tag = tx
                .query_row(
                    "SELECT return_id FROM work_routes
                 WHERE generation=? AND host=? AND session=? AND request_key=?",
                    params![generation, host.key(), session, hash],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
                .ok_or_else(denied)?;
            args["return_id"] = json!(tag);
        } else if !tx
            .prepare(
                "SELECT 1 FROM work_routes WHERE generation=? AND host=? AND session=? AND tid=?",
            )?
            .exists(params![
                generation,
                host.key(),
                session,
                args["thread_id"].as_str()
            ])?
        {
            return Err(denied());
        }
        tx.commit()?;
        Ok(())
    }

    pub fn sent(&self, tag: Option<&str>, result: &Value) -> Result<()> {
        let Some((host, session)) = &self.work else {
            return Ok(());
        };
        let msg = &result["message"];
        let tid = msg["thread_id"]
            .as_str()
            .filter(|s| canonical_id(s))
            .ok_or_else(bad_response)?;
        let mid = msg["id"]
            .as_str()
            .filter(|s| canonical_id(s))
            .ok_or_else(bad_response)?;
        let seq = msg["sequence"].as_i64().ok_or_else(bad_response)?;
        let recipient = msg["recipient"].as_str().ok_or_else(bad_response)?;
        let mut conn = db()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let generation = &self.binding.generation;
        if let Some(tag) = tag {
            bind(&tx, generation, tag, tid)?;
        }
        if !tx
            .prepare(
                "SELECT 1 FROM work_routes WHERE generation=? AND host=? AND session=? AND tid=?",
            )?
            .exists(params![generation, host.key(), session, tid])?
        {
            return Err(denied());
        }
        tx.execute(
            "INSERT OR IGNORE INTO work_sent VALUES(?,?,?,?,?)",
            params![generation, tid, mid, seq, recipient],
        )?;
        tx.commit()?;
        Ok(())
    }
}

fn bind(conn: &Connection, generation: &str, tag: &str, tid: &str) -> Result<()> {
    let changed = conn.execute(
        "UPDATE work_routes SET tid=?1
         WHERE generation=?2 AND return_id=?3 AND (tid IS NULL OR tid=?1)",
        params![tid, generation, tag],
    )?;
    if changed != 1 {
        return Err(denied());
    }
    Ok(())
}

pub enum Destination {
    Main,
    Work,
    Retired,
}

/// Only an authenticated inbox response carries a return ID. Never parse mail
/// text for routing. If the pairing was moved, leave the reply unread.
pub fn destination(binding: &Binding, item: &Value, tid: &str) -> Result<Destination> {
    let Some(tag) = item.get("return_id") else {
        return Ok(if binding.session.is_empty() {
            Destination::Retired
        } else {
            Destination::Main
        });
    };
    let tag = tag
        .as_str()
        .filter(|s| canonical_id(s))
        .ok_or_else(bad_response)?;
    let mut conn = db()?;
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let Some((host, session)) = tx
        .query_row(
            "SELECT host,session FROM work_routes
             WHERE generation=? AND return_id=? AND (tid IS NULL OR tid=?)",
            params![binding.generation, tag, tid],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
    else {
        return Ok(Destination::Retired);
    };
    bind(&tx, &binding.generation, tag, tid)?;
    // Only metadata on a routed, authenticated inbox message grants access.
    for attachment in item["attachments"].as_array().into_iter().flatten() {
        let id = attachment["id"]
            .as_str()
            .filter(|s| canonical_id(s))
            .ok_or_else(bad_response)?;
        tx.execute(
            "INSERT OR IGNORE INTO work_received VALUES(?,?,?)",
            params![binding.generation, tid, id],
        )?;
    }
    tx.commit()?;
    match host.as_str() {
        "codex" | "claude" if canonical_id(&session) => Ok(Destination::Work),
        _ => Err(denied()),
    }
}

// The 0.15.0 ledger could stop on a work reply. Preserve uncertainty in
// the originating chat before releasing that cursor. Main notices and
// previous pairings can never satisfy this lookup.
pub fn isolate_legacy(binding: &Binding, mid: &str, seq: i64) -> Result<bool> {
    Ok(db()?.execute(
        "UPDATE notices SET desktop_pending=2 WHERE generation=? AND mid=? AND seq=?
         AND EXISTS (SELECT 1 FROM notice_targets WHERE generation=notices.generation
            AND mid=notices.mid AND host='codex' AND return_id IS NOT NULL)",
        params![binding.generation, mid, seq],
    )? == 1)
}

pub fn uncertain_codex(conn: &Connection, generation: &str) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare_cached(
        "SELECT mid,session FROM notice_targets WHERE generation=? AND host='codex'
         AND return_id IS NOT NULL AND desktop_pending=2 ORDER BY seq",
    )?;
    let mut rows = stmt.query([generation])?;
    let mut uncertain = Vec::new();
    while let Some(row) = rows.next()? {
        let session = row.get::<_, String>(1)?;
        // A live queue invocation is still in flight, not a failed handoff.
        let _guard = match crate::receiver::work_lock(&session) {
            Ok(guard) => guard,
            Err(e) if e.code == "in_use" => continue,
            Err(e) => return Err(e),
        };
        uncertain.push(json!({"message_id":row.get::<_,String>(0)?,
            "thread":format!("codex://threads/{session}")}));
    }
    Ok(uncertain)
}

pub fn claim_codex(binding: &Binding, mid: &str, session: &str) -> Result<bool> {
    Ok(db()?.execute(
        "UPDATE notices SET desktop_pending=2 WHERE generation=? AND mid=? AND desktop_pending=1
         AND EXISTS(SELECT 1 FROM waiting_notices WHERE generation=notices.generation
           AND mid=notices.mid AND host='codex' AND session=? AND return_id IS NOT NULL)",
        params![binding.generation, mid, session],
    )? == 1)
}

// The only submission was rejected before a pause or an acknowledgement.
// waiting_notices continues to exclude paused, moved and acknowledged mail.
pub fn release_codex(binding: &Binding, mid: &str) -> Result<()> {
    db()?.execute(
        "UPDATE notices SET desktop_pending=1 WHERE generation=? AND mid=? AND desktop_pending=2",
        params![binding.generation, mid],
    )?;
    Ok(())
}

pub fn finish_codex(binding: &Binding, mid: &str, confirmed: bool) -> Result<()> {
    let mut conn = db()?;
    let tx = conn.transaction()?;
    let changed = tx.execute(
        "UPDATE notices SET desktop_pending=0 WHERE generation=? AND mid=? AND desktop_pending=2",
        params![binding.generation, mid],
    )?;
    if changed == 1 && confirmed {
        tx.execute("INSERT OR IGNORE INTO pending_receipts SELECT generation,? FROM bindings WHERE generation=?",
            params![mid, binding.generation])?;
    }
    tx.commit()?;
    Ok(())
}

pub fn resolve_codex(origin: &str, identity: &Value, mid: &str, retry: bool) -> Result<bool> {
    let conn = db()?;
    let Some((generation, session)) = conn
        .query_row(
            "SELECT n.generation,n.session FROM notice_targets n JOIN bindings b USING(generation)
         WHERE b.origin=? AND b.agent_id=? AND n.mid=? AND n.host='codex'
           AND n.return_id IS NOT NULL AND n.desktop_pending=2",
            params![origin, identity["agent_id"].as_i64(), mid],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
    else {
        return Ok(false);
    };
    let _guard = crate::receiver::work_lock(&session)?;
    Ok(conn.execute(
        "UPDATE notices SET desktop_pending=? WHERE generation=? AND mid=? AND desktop_pending=2",
        params![retry, generation, mid],
    )? == 1)
}

pub fn pending_claude(conn: &Connection, session: &str) -> Result<Option<(String, String)>> {
    let mut stmt = conn.prepare_cached(
        "SELECT generation,mid FROM waiting_notices
         WHERE host='claude' AND session=? ORDER BY seq LIMIT 1",
    )?;
    Ok(stmt
        .query_row([session], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?)
}

pub(super) async fn supervisor_tick(
    tick: &mut tokio::time::Interval,
    monitor: std::pin::Pin<&mut impl Future<Output = Result<()>>>,
) -> Result<()> {
    tokio::select! {
        biased;
        result = monitor => result,
        _ = tick.tick() => Ok(()),
    }
}

/// Each Claude monitor can drain only its own session. The monitor holding
/// the mailbox socket may belong to a different chat in the same project.
pub async fn wake_claude(
    conn: &Connection,
    session: &str,
    desktop: bool,
    signalled: &mut Option<String>,
) -> Result<()> {
    use std::io::Write;
    let Some((generation, mid)) = pending_claude(conn, session)? else {
        *signalled = None;
        return Ok(());
    };
    if !canonical_id(&mid) {
        return Err(bad_response());
    }
    if desktop {
        if signalled.as_ref() != Some(&mid) {
            crate::receiver::desktop_signal()?;
            *signalled = Some(mid);
        }
        return Ok(());
    }
    let Some(prompt) =
        super::notice::pending(&generation, &mid, Host::Claude, session, false).await?
    else {
        return Ok(());
    };
    let claimed = conn.execute(
        "UPDATE notices SET desktop_pending=0 WHERE generation=? AND mid=? AND desktop_pending=1
         AND EXISTS(SELECT 1 FROM waiting_notices WHERE generation=notices.generation
           AND mid=notices.mid AND host='claude' AND session=?)",
        params![generation, mid, session],
    )?;
    if claimed == 1 {
        let mut out = std::io::stdout().lock();
        writeln!(out, "{prompt}")?;
        out.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, time::Duration};

    #[tokio::test]
    async fn pending_preview_survives_receiver_ticks_and_propagates_monitor_errors() {
        let started = Cell::new(0);
        let ready = tokio::sync::Notify::new();
        let monitor = async {
            started.set(started.get() + 1);
            ready.notified().await;
            Err(denied())
        };
        tokio::pin!(monitor);
        let mut tick = tokio::time::interval(Duration::from_millis(1));
        for _ in 0..2 {
            tokio::time::timeout(
                Duration::from_secs(1),
                supervisor_tick(&mut tick, monitor.as_mut()),
            )
            .await
            .unwrap()
            .unwrap();
            assert_eq!(started.get(), 1);
        }
        ready.notify_one();
        let error = supervisor_tick(&mut tick, monitor.as_mut())
            .await
            .unwrap_err();
        assert_eq!(error.code, "wrong_chat");
    }
}
