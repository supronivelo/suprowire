//! Local chat identifiers stay on the device. Owner accounts can list their
//! remote receivers in detail. Activity sharing is optional per receiving chat.
use crate::{pairing, profile};
use futures_util::future::join_all;
use serde_json::{Value, json};
use std::time::Duration;
use suprowire::{Address, Error, Result, canonical_id};
use tokio::time::{Instant, sleep, timeout};

fn connected(state: &Value) -> bool {
    state == "online"
}

/// The five states people see. Receiver details stay in --diagnostic.
fn human(row: &Value) -> &'static str {
    if row["uncertain_work"].is_array()
        || row["withheld_messages"].as_i64() > Some(0)
        || row["reopen"] == "failed"
    {
        return "needs_action";
    }
    match row["state"].as_str().unwrap_or("unknown") {
        "paused" => "paused",
        "online" => match row["route"].as_str().unwrap_or("unverified") {
            // A Claude CLI monitor that holds its session lock receives directly.
            "queue_ready" | "desktop_ready" | "monitor_unverified" => "ready",
            "desktop_blocked" | "queue_unavailable" => "needs_action",
            _ => "online",
        },
        "waiting" | "offline" | "registered" | "off" | "unknown" | "connecting"
        | "reconnecting" => "offline",
        _ => "needs_action",
    }
}

fn next_step(row: &Value, state: &str) -> Option<String> {
    let local = row["session"].is_string();
    let client = row["client"].as_str().unwrap_or_default();
    Some(match state {
        "ready" => return None,
        "paused" => format!(
            "Paused until {}. Run 'suprowire resume' in this chat to resume now.",
            row["paused_until"].as_str().unwrap_or("the deadline")
        ),
        "online" | "offline" if !local => return None,
        "online" | "offline" => match (row["state"].as_str(), client) {
            (Some("connecting" | "reconnecting"), _) => {
                "Check the connection to the server. Mail waits on the server.".into()
            }
            (Some("unknown"), _) => {
                "The account could not be reached. Check the connection and run status again."
                    .into()
            }
            // Codex Desktop opens a closed chat in the background to answer.
            (_, "codex") if state == "online" => {
                "SuproWire opens this chat in the background to answer mail. Open it in Codex to follow along.".into()
            }
            (_, "codex") => "Run 'suprowire install codex' to restart the SuproWire service, then open this chat.".into(),
            // The service holds the mail and opens the chat in Claude Desktop.
            (_, "claude") if state == "online" && row["route"] == "desktop_waiting" => {
                "SuproWire opens this chat in Claude Desktop to answer mail. This brings Claude to the front. Where the system reports idle time, it waits until nobody is using the computer.".into()
            }
            _ => "Reopen this Claude Code session or reload its plugins. Waiting mail arrives there.".into(),
        },
        _ => {
            if let Some(step) = row["withheld_next_step"].as_str() {
                return Some(step.into());
            }
            if row["uncertain_work"].is_array() {
                return Some(
                    "Check the chat for the previous notice, then run 'suprowire status --diagnostic'.".into(),
                );
            }
            match (row["state"].as_str(), row["route"].as_str(), client) {
                (Some("disabled"), _, _) => {
                    "This address is disabled. Ask the workspace owner to restore access.".into()
                }
                (Some("uncertain"), _, _) => {
                    "Check the chat for the previous notice before resolving delivery.".into()
                }
                (_, Some("desktop_waiting"), _) if row["reopen"] == "failed" => {
                    "SuproWire could not open this chat in Claude Desktop. Open it to receive the waiting mail.".into()
                }
                (_, Some("desktop_blocked"), _) => {
                    "Claude declined the prompt. Resume this Code session or reload the plugin."
                        .into()
                }
                (_, _, "codex") => "Check the Codex installation and reopen this chat.".into(),
                _ => "Run 'suprowire status --diagnostic' for details.".into(),
            }
        }
    })
}

/// Schema 3 rows: what a person or a status widget needs, nothing more.
fn present(row: Value) -> Value {
    let state = human(&row);
    let mut item = json!({"agent":row["agent"],"client":row["client"],"state":state});
    if let Some(ns) = row["namespace"]
        .as_str()
        .filter(|ns| *ns != suprowire::DEFAULT_NAMESPACE)
    {
        item["workspace"] = json!(ns);
    }
    for key in [
        "project",
        "current",
        "paused_until",
        "previews",
        "activity",
        "activity_ttl",
        "activity_sharing",
        "creation_type",
        "server_admin",
        "computer",
    ] {
        if let Some(value) = row.get(key).filter(|v| !v.is_null()) {
            item[key] = value.clone();
        }
    }
    if row["visibility"].is_string() {
        item["visibility"] = crate::visibility_label(&row["visibility"]);
    }
    if let Some(id) = row["session"].as_str()
        && row["client"] == "codex"
        && canonical_id(id)
    {
        item["thread"] = json!(format!("codex://threads/{id}"));
    }
    if let Some(step) = next_step(&row, state) {
        item["next_step"] = json!(step);
    }
    item
}

/// A chat on another computer reports only whether its receiver is
/// connected. Its exact state shows in status on that computer.
fn label(state: &str, elsewhere: bool) -> &'static str {
    match state {
        "online" if elsewhere => "Online (other computer)",
        "ready" => "Ready",
        "online" => "Online (chat closed)",
        "offline" => "Offline",
        "paused" => "Paused",
        _ => "Needs action",
    }
}

/// A receiver starting here reaches the server before this computer records
/// it. Its chat keeps the local row instead of showing as another computer's.
fn on_this_computer(agent: &Value, this: Option<&crate::computer::Computer>) -> bool {
    this.is_some_and(|this| agent["computer"]["id"].as_str() == Some(this.id.as_str()))
}

/// The name of the other computer that runs a chat. Only its owner sees it.
fn copy_computer(row: &mut Value, agent: &Value, this: Option<&crate::computer::Computer>) {
    let computer = &agent["computer"];
    if let (Some(id), Some(name)) = (computer["id"].as_str(), computer["name"].as_str())
        && this.is_none_or(|this| this.id != id)
        && let Some(name) = suprowire::computer::name(name)
    {
        row["computer"] = json!(name);
    }
}

/// Print a table for people. --json keeps the machine contract.
pub fn render(mut result: Value, json: bool) -> Result<Value> {
    result["schema"] = json!(3);
    if json {
        return Ok(result);
    }
    print!("{}", table(&result));
    Ok(Value::Null)
}

fn table(result: &Value) -> String {
    let rows = result["chats"].as_array().cloned().unwrap_or_default();
    let mut out = String::new();
    if rows.is_empty() {
        out.push_str("No connected chats. Run 'suprowire connect' in a chat to start.\n");
    } else {
        let lines: Vec<[String; 5]> = rows
            .iter()
            .map(|r| {
                let here = if r["current"] == true {
                    " (this chat)"
                } else {
                    ""
                };
                [
                    format!("{}{here}", r["agent"].as_str().unwrap_or("?")),
                    r["client"].as_str().unwrap_or("").into(),
                    r["project"].as_str().unwrap_or("-").into(),
                    match r["visibility"].as_str() {
                        Some("shared") => "Shared".into(),
                        Some("private") => "Private".into(),
                        _ => "-".into(),
                    },
                    // Only chats on this computer report whether they are current.
                    match (r["state"].as_str(), r["computer"].as_str()) {
                        (Some("online"), Some(computer)) if r.get("current").is_none() => {
                            format!("Online ({computer})")
                        }
                        (state, _) => label(state.unwrap_or(""), r.get("current").is_none()).into(),
                    },
                ]
            })
            .collect();
        let head = ["ADDRESS", "CLIENT", "PROJECT", "VISIBILITY", "STATE"];
        let widths: Vec<usize> = (0..5)
            .map(|i| {
                lines
                    .iter()
                    .map(|l| l[i].chars().count())
                    .chain([head[i].len()])
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        let mut line = |cells: [&str; 5]| {
            let text = cells
                .iter()
                .zip(&widths)
                .map(|(c, w)| format!("{c:<w$}"))
                .collect::<Vec<_>>()
                .join("  ");
            out.push_str(text.trim_end());
            out.push('\n');
        };
        line(head);
        for l in &lines {
            line([&l[0], &l[1], &l[2], &l[3], &l[4]]);
        }
        let steps: Vec<_> = rows
            .iter()
            .filter_map(|r| Some((r["agent"].as_str()?, r["next_step"].as_str()?)))
            .collect();
        if !steps.is_empty() {
            out.push('\n');
            for (agent, step) in steps {
                out.push_str(&format!("{agent}: {step}\n"));
            }
        }
    }
    if let Some(n) = result["unavailable_accounts"].as_u64() {
        out.push_str(&format!(
            "\n{n} account(s) could not be reached. Their chats may be shown as Offline.\n"
        ));
    }
    if let Some(status) = result["update"]["status"].as_str() {
        let target = result["update"]["target"]
            .as_str()
            .unwrap_or("a newer version");
        let line = match status {
            "available" => format!("Update {target} is available. Run 'suprowire update now'."),
            "server_older" => format!("The server runs {target}, older than this client."),
            _ => format!("The last update check failed ({status}). Run 'suprowire update now'."),
        };
        out.push_str(&format!("\n{line}\n"));
    }
    if let Some(warning) = result["service_warning"].as_str() {
        out.push_str(&format!(
            "\nThe background service did not start: {warning}\nRun 'suprowire install claude' to try again.\n"
        ));
    }
    out
}

pub async fn confirmation(paired: Value) -> Result<Value> {
    // An account recovery lists addresses. It pairs nothing yet.
    if paired["session"].is_null() {
        return Ok(paired);
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let local = pairing::status()?;
        let here = local["bindings"]
            .as_array()
            .and_then(|b| {
                b.iter().find(|r| {
                    ["server", "client", "session", "namespace", "agent"]
                        .iter()
                        .all(|field| r[*field] == paired[*field])
                })
            })
            .ok_or_else(|| Error::local("not_paired", "The chat pairing changed during setup."))?;
        if Instant::now() >= deadline
            || !(matches!(
                here["state"].as_str(),
                Some("waiting" | "connecting" | "reconnecting")
            ) || (here["state"] == "online" && here["route"] == "desktop_waiting"))
        {
            let mut result = present(here.clone());
            result["schema"] = json!(3);
            if let Some(notice) = here.get("activity_notice") {
                result["activity_notice"] = notice.clone();
            }
            if let Some(admin) = paired.get("server_admin") {
                result["server_admin"] = admin.clone();
            }
            if result["visibility"] == "shared"
                && let Some(notice) = paired.get("visibility_notice")
            {
                result["visibility_notice"] = notice.clone();
            }
            for key in ["restored", "previous_address", "addresses"] {
                if let Some(value) = paired.get(key) {
                    result[key] = value.clone();
                }
            }
            return Ok(result);
        }
        sleep(Duration::from_millis(100)).await;
    }
}

async fn directory(account: &Value) -> Result<Value> {
    let ns = account["namespace"]
        .as_str()
        .ok_or_else(|| Error::invalid("namespace"))?;
    let owner = profile::load(&pairing::owner_path_for(
        Some(ns),
        account["server"].as_str(),
    )?)?;
    if owner.identity() != account["server"] {
        return Err(Error::invalid("server"));
    }
    owner.call("agents", json!({})).await
}

/// Internal joins use the stable pin. Show the effective destination only at
/// the CLI boundary, after computing receiver state from the original ledger.
pub fn diagnostic() -> Result<Value> {
    let mut result = pairing::status()?;
    result["schema"] = json!(3);
    #[cfg(unix)]
    if let Some(update) = crate::updates::notice() {
        result["update"] = update;
    }
    if let Some(warning) = crate::install::service_warning() {
        result["service_warning"] = json!(warning);
    }
    for group in ["accounts", "bindings"] {
        for row in result[group].as_array_mut().unwrap() {
            if let Some(url) = row["server"].as_str() {
                row["server"] = json!(crate::cutover::endpoint(url));
            }
            if row.get("visibility").is_some() {
                row["visibility"] = crate::visibility_label(&row["visibility"]);
            }
        }
    }
    Ok(result)
}

pub async fn overview() -> Result<Value> {
    // A failed refresh must not hide a different server's working receivers.
    let budget = Duration::from_secs(4);
    let _ = timeout(budget, pairing::sync(None)).await;
    let local = pairing::status()?;
    let this = crate::computer::local().ok();
    let mut rows = local["bindings"].as_array().unwrap().clone();
    let accounts: Vec<_> = local["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|account| account["has_owner_profile"] == true)
        .collect();
    let directories = join_all(
        accounts
            .iter()
            .map(|account| timeout(budget, directory(account))),
    )
    .await;
    let mut unavailable = 0;
    for (account, response) in accounts.iter().zip(directories) {
        let listing = response.ok().and_then(Result::ok);
        let Some(agents) = listing.as_ref().and_then(|v| v["agents"].as_array()) else {
            unavailable += 1;
            for row in &mut rows {
                if row["server"] == account["server"]
                    && row["namespace"] == account["namespace"]
                    && connected(&row["state"])
                {
                    row["state"] = json!("unknown");
                }
            }
            continue;
        };
        for agent in agents {
            let Some(address) = agent["agent"].as_str().and_then(Address::parse) else {
                continue;
            };
            if account["owner"] != address.owner || account["namespace"] != address.namespace {
                continue;
            }
            let state = agent["state"]
                .as_str()
                .filter(|s| matches!(*s, "online" | "offline" | "registered" | "disabled"))
                .unwrap_or("unknown");
            let client = agent["client"]
                .as_str()
                .filter(|s| matches!(*s, "codex" | "claude"))
                .unwrap_or("unknown");
            let Some(visibility) = agent["visibility"]
                .as_str()
                .filter(|v| matches!(*v, "private" | "namespace"))
            else {
                continue;
            };
            if let Some(row) = rows.iter_mut().find(|r| {
                r["server"] == account["server"]
                    && r["agent"] == agent["agent"]
                    && r["agent_id"] == agent["agent_id"]
            }) {
                row["visibility"] = json!(visibility);
                if let Some(creation) = profile::creation_type(agent) {
                    row["creation_type"] = json!(creation);
                }
                if row["state"] == "paused" {
                    if state == "disabled" {
                        row["state"] = json!("disabled");
                        row.as_object_mut().unwrap().remove("paused_until");
                    }
                    continue;
                }
                if state == "online"
                    && !connected(&row["state"])
                    && !on_this_computer(agent, this.as_ref())
                {
                    // A stored local assignment does not identify a live socket elsewhere.
                    row["state"] = json!(state);
                    row["client"] = json!(client);
                    let fields = row.as_object_mut().unwrap();
                    for key in [
                        "session",
                        "project",
                        "current",
                        "previews",
                        "background",
                        "activity_sharing",
                        "activity_notice",
                    ] {
                        fields.remove(key);
                    }
                    crate::activity::copy_remote(row, agent);
                    copy_computer(row, agent, this.as_ref());
                } else if connected(&row["state"]) && state != "online" {
                    row["state"] = json!("unknown");
                }
            } else {
                let mut row = json!({"server":account["server"],"agent":agent["agent"],"namespace":address.namespace,
                    "client":client,"state":state,"visibility":visibility});
                if let Some(creation) = profile::creation_type(agent) {
                    row["creation_type"] = json!(creation);
                }
                crate::activity::copy_remote(&mut row, agent);
                copy_computer(&mut row, agent, this.as_ref());
                rows.push(row);
            }
        }
    }
    // Keep the normal display compact. Expose an endpoint only where
    // the same namespace is present on more than one organization.
    let mut origins = std::collections::BTreeMap::<_, std::collections::BTreeSet<_>>::new();
    for row in rows.iter().chain(local["accounts"].as_array().unwrap()) {
        origins
            .entry(row["namespace"].as_str().unwrap())
            .or_default()
            .insert(row["server"].as_str().unwrap());
    }
    let visible = rows
        .iter()
        .map(|r| {
            let mut item = present(r.clone());
            if origins[r["namespace"].as_str().unwrap()].len() > 1 {
                item["server"] = json!(crate::cutover::endpoint(r["server"].as_str().unwrap()));
            }
            item
        })
        .collect::<Vec<_>>();
    let mut result = json!({"schema":3,"chats":visible});
    if let Some(this) = this {
        result["computer"] = json!({"id":this.id,"name":this.name});
    }
    #[cfg(unix)]
    if let Some(update) = crate::updates::notice() {
        result["update"] = update;
    }
    if let Some(warning) = crate::install::service_warning() {
        result["service_warning"] = json!(warning);
    }
    if unavailable > 0 {
        result["unavailable_accounts"] = json!(unavailable);
    }
    Ok(result)
}

#[test]
fn a_remote_chat_keeps_the_lifetime_of_its_activity() {
    // Another computer's chat reports activity that a widget must expire.
    let row = present(json!({
        "agent":"alice/shop/code","client":"codex","state":"online","namespace":"shop",
        "activity":"working","activity_ttl":30,"route":"internal-detail"
    }));
    assert_eq!(
        row,
        json!({
            "agent":"alice/shop/code","client":"codex","state":"online","workspace":"shop",
            "activity":"working","activity_ttl":30
        })
    );
}

#[test]
fn a_chat_on_another_computer_is_not_called_closed() {
    let result = json!({"chats":[
        {"agent":"alice/shop/code","client":"codex","state":"online","project":"shop","current":false},
        {"agent":"alice/shop/web","client":"claude","state":"online"},
        {"agent":"alice/shop/api","client":"codex","state":"online","computer":"Studio Mac"}
    ]});
    let text = table(&result);
    let line = |agent: &str| {
        text.lines()
            .find(|l| l.starts_with(agent))
            .unwrap()
            .to_owned()
    };
    assert!(line("alice/shop/code ").ends_with("Online (chat closed)"));
    assert!(line("alice/shop/web ").ends_with("Online (other computer)"));
    assert!(line("alice/shop/api ").ends_with("Online (Studio Mac)"));
}

#[test]
fn only_a_chat_on_another_computer_names_that_computer() {
    let this = crate::computer::Computer {
        id: "0123456789abcdef0123456789abcdef".into(),
        name: "Laptop".into(),
    };
    let agent = |id: &str| json!({"computer":{"id":id,"name":" Studio\nMac "}});
    let mut row = json!({});
    copy_computer(&mut row, &agent(&this.id), Some(&this));
    assert_eq!(row, json!({}));
    copy_computer(
        &mut row,
        &agent("fedcba9876543210fedcba9876543210"),
        Some(&this),
    );
    assert_eq!(present(row)["computer"], "Studio Mac");
}
