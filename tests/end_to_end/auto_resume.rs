// Exercise the real supervisor, mailbox ledger and paired MCP with offline
// substitutes for the CLI processes. No developer's sessions or credentials.
use super::*;
use futures_util::SinkExt;
use rusqlite::OptionalExtension;
use std::os::unix::fs::PermissionsExt;

fn executable(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

fn daemon(root: &Path) -> Child {
    command(CLI, root)
        .env("PATH", root)
        .arg("daemon")
        .spawn()
        .unwrap()
}

async fn wait_for_file(path: &Path) {
    timeout(WAIT, async {
        while !path.exists() {
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .unwrap()
}

/// The wake helper leaves once the chat is idle with nothing queued. Waiting
/// for it keeps detached helpers from outliving the test.
pub(super) async fn wait_for_wake(root: &Path, session: &str) {
    let path = root
        .join("state")
        .join(format!("codex-wake-{session}.lock"));
    timeout(WAIT, async {
        loop {
            if fs::File::open(&path).is_ok_and(|file| file.try_lock().is_ok()) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn a_sleeping_desktop_thread_is_woken_without_the_cli_daemon() {
    queue_without_resume("vscode", "Codex Desktop", false, false).await;
}

// Keep the test's launcher and display isolated from the real desktop.
fn with_desktop(root: &Path, session: &str, submission: &str) -> Child {
    let launcher = if cfg!(target_os = "macos") {
        "open"
    } else {
        "gio"
    };
    executable(
        &root.join(launcher),
        r#"#!/bin/sh
set -eu
printf '%s\n' "$@" >> links
if [ -f edit-on-open ]; then : > edited-item; fi
if [ -f fail-open ]; then exit 1; fi
: > link-accepted
"#,
    );
    fake_idle(root);
    if root.join("idle-unknown").exists() {
        // Some Linux desktops never post an idle hint. A Mac can also
        // return a successful ioreg query with no HID idle time.
        executable(
            &root.join("loginctl"),
            "#!/bin/sh\nprintf 'IdleHint=no\\nIdleSinceHint=0\\n'\n",
        );
        executable(&root.join("ioreg"), "#!/bin/sh\nexit 0\n");
    } else if !root.join("active").exists() {
        fs::write(root.join("away"), "").unwrap();
    }
    // The receiver started before the display. Only the user's service
    // manager knows the current graphical environment.
    executable(
        &root.join("systemd-run"),
        r#"#!/bin/sh
set -eu
[ -z "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ] || exit 1
printf '%s\n' "$@" >> unit-args
while [ "$1" != -- ]; do shift; done
shift
[ "$1" = /usr/bin/gio ] || exit 1
shift
exec "$HOME/gio" "$@"
"#,
    );
    shared_command(root, session, submission)
        .env("USER", "tester")
        .env("XDG_RUNTIME_DIR", root.join("test-runtime"))
        .spawn()
        .unwrap()
}

fn fake_idle(root: &Path) {
    // Linux and macOS report idleness differently.
    executable(
        &root.join("loginctl"),
        "#!/bin/sh\nidle=no\n[ -f \"$HOME/away\" ] && idle=yes\nprintf 'IdleHint=%s\\nIdleSinceHint=1000000\\n' \"$idle\"\n",
    );
    executable(
        &root.join("pmset"),
        "#!/bin/sh\nprintf 'Assertion status system-wide:\\n   PreventUserIdleDisplaySleep    0\\n'\n",
    );
    executable(
        &root.join("ioreg"),
        "#!/bin/sh\nt=0\n[ -f \"$HOME/away\" ] && t=999000000000\nprintf '  \"HIDIdleTime\" = %s\\n' \"$t\"\n",
    );
}

#[tokio::test]
async fn desktop_takes_the_writer_after_link_acceptance_and_keeps_it_for_remote() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let session = Uuid::new_v4().to_string();
    let submission = Uuid::new_v4().to_string();
    codex_origin(root, &session, "vscode", "Codex Desktop");
    fs::write(root.join("queue-changed-once"), "").unwrap();
    let _daemon = with_desktop(root, &session, &submission);
    value(&mut session_cmd(
        root,
        "codex",
        &session,
        &["connect", "--profile", "review"],
    ))
    .await;
    online(root, &session).await;
    let msg = lab.send("No message text on the command line").await;
    receipt(&lab, "code", msg["id"].as_str().unwrap()).await;
    wait_for_file(&root.join("link-accepted")).await;
    assert_eq!(
        fs::read_to_string(root.join("listings"))
            .unwrap()
            .lines()
            .count(),
        2
    );
    #[cfg(target_os = "linux")]
    {
        let unit = fs::read_to_string(root.join("unit-args")).unwrap();
        for expected in [
            "--user",
            "--wait",
            "--property=ExitType=cgroup",
            "--property=PartOf=graphical-session.target",
            "--property=ExecStartPre=/usr/bin/test -n ${WAYLAND_DISPLAY}${DISPLAY}",
            "--property=ExecStartPre=/usr/bin/test ${HOME} = ${SUPROWIRE_WAKE_HOME}",
            &format!("--setenv=SUPROWIRE_WAKE_HOME={}", root.display()),
        ] {
            assert!(unit.lines().any(|a| a == expected), "{expected}");
        }
        assert!(!unit.contains("--scope"));
    }
    // The launcher already exited successfully. Desktop is still starting.
    tokio::time::sleep(Duration::from_millis(450)).await;
    let helper = fs::File::open(root.join(format!("state/codex-wake-{session}.lock"))).unwrap();
    assert!(matches!(
        helper.try_lock(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    assert!(!root.join("resumptions").exists());
    let dir = root.join(".codex/thread-writer-locks");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{session}.lock"));
    let writer = fs::File::create(&path).unwrap();
    // A hard link makes ownership ambiguous. Do not treat it as a claim.
    let other = dir.join("other");
    fs::hard_link(&path, &other).unwrap();
    tokio::time::sleep(Duration::from_millis(650)).await;
    assert!(matches!(
        helper.try_lock(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    fs::remove_file(other).unwrap();
    writer.try_lock().unwrap();
    // Leave the queue visible until the helper exits. The writer alone is
    // sufficient and a subsequent user turn belongs to Desktop.
    wait_for_wake(root, &session).await;
    // Neither another wake nor a user's own prompt can transfer ownership.
    fs::write(root.join("foreign-item"), "").unwrap();
    let wake = value(
        command(CLI, root)
            .env("PATH", root)
            .env("WAYLAND_DISPLAY", "test-display")
            .args(["internal", "wake-codex", "--thread", &session]),
    )
    .await;
    assert_eq!(wake, json!({"woken":false,"reason":"loaded"}));
    let flag = if cfg!(target_os = "macos") {
        "-g"
    } else {
        "open"
    };
    assert_eq!(
        fs::read_to_string(root.join("links")).unwrap(),
        format!("{flag}\ncodex://threads/{session}\n")
    );
    assert_eq!(
        fs::read_to_string(root.join("additions"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    for path in [
        "resumptions",
        "approvals",
        "interrupts",
        "deletions",
        "forbidden",
    ] {
        assert!(!root.join(path).exists(), "{path}");
    }
}

#[tokio::test]
async fn an_unknown_frontend_never_opens_a_link_in_desktop() {
    private_resume("other-editor", None).await;
}

#[tokio::test]
async fn an_active_user_keeps_their_visible_chat() {
    private_resume("Codex Desktop", Some("active")).await;
}

#[tokio::test]
async fn missing_idle_time_keeps_the_visible_chat_and_processes_mail_once() {
    private_resume("Codex Desktop", Some("idle-unknown")).await;
}

#[tokio::test]
async fn failed_queue_probes_leave_the_fallback_to_check_the_queue() {
    private_resume("Codex Desktop", Some("list-errors")).await;
}

#[tokio::test]
async fn a_link_accepted_without_a_writer_still_wakes_the_chat_once() {
    private_resume("Codex Desktop", None).await;
}

async fn private_resume(origin: &str, marker: Option<&str>) {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let session = Uuid::new_v4().to_string();
    let submission = Uuid::new_v4().to_string();
    codex_origin(root, &session, "vscode", origin);
    if let Some(marker) = marker {
        fs::write(root.join(marker), "").unwrap();
    }
    let _daemon = with_desktop(root, &session, &submission);
    value(&mut session_cmd(
        root,
        "codex",
        &session,
        &["connect", "--profile", "review"],
    ))
    .await;
    online(root, &session).await;
    let msg = lab.send("Preserve the previous wake path").await;
    receipt(&lab, "code", msg["id"].as_str().unwrap()).await;
    let launched = origin == "Codex Desktop" && marker.is_none();
    if launched {
        wait_for_file(&root.join("link-accepted")).await;
        // The launcher has exited but the chat never loads. The helper
        // must still give Desktop time to claim it.
        tokio::time::sleep(Duration::from_secs(26)).await;
        assert!(!root.join("resumptions").exists());
    }
    wait_for_file(&root.join("approvals")).await;
    wait_for_wake(root, &session).await;
    let links = fs::read_to_string(root.join("links")).unwrap_or_default();
    assert_eq!(links.matches("codex://").count(), usize::from(launched));
    assert_eq!(
        root.join("failed-twice").exists(),
        marker == Some("list-errors")
    );
    for file in ["additions", "resumptions", "approvals"] {
        assert_eq!(
            fs::read_to_string(root.join(file)).unwrap().lines().count(),
            1,
            "{file}"
        );
    }
    assert!(!root.join("forbidden").exists());
}

#[tokio::test]
async fn failed_desktop_launch_rechecks_the_queue_before_private_resume() {
    for edited in [false, true] {
        let lab = Lab::new().await;
        let root = lab.root.path();
        let session = Uuid::new_v4().to_string();
        let submission = Uuid::new_v4().to_string();
        codex_origin(root, &session, "cli", "codex-tui");
        fs::write(root.join("fail-open"), "").unwrap();
        if edited {
            fs::write(root.join("edit-on-open"), "").unwrap();
        }
        let _daemon = with_desktop(root, &session, &submission);
        value(
            session_cmd(root, "codex", &session, &["connect", "--profile", "review"])
                .env("CODEX_INTERNAL_ORIGINATOR_OVERRIDE", "Codex Desktop"),
        )
        .await;
        online(root, &session).await;
        let msg = lab.send("Only wake the original item").await;
        receipt(&lab, "code", msg["id"].as_str().unwrap()).await;
        wait_for_file(&root.join("links")).await;
        wait_for_wake(root, &session).await;
        assert!(
            fs::read_to_string(root.join("listings"))
                .unwrap()
                .lines()
                .count()
                >= 2
        );
        assert_eq!(
            fs::read_to_string(root.join("additions"))
                .unwrap()
                .lines()
                .count(),
            1
        );
        assert_eq!(root.join("resumptions").exists(), !edited);
        assert_eq!(root.join("approvals").exists(), !edited);
        assert!(!root.join("forbidden").exists());
    }
}

#[tokio::test]
async fn mail_queued_while_a_helper_holds_the_thread_gets_a_follow_up_wake() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let session = Uuid::new_v4().to_string();
    let submission = Uuid::new_v4().to_string();
    codex_origin(root, &session, "vscode", "Codex Desktop");
    // An earlier helper is leaving: it still holds the thread's writer lock
    // and its own lock after its last look at the queue.
    let dir = root.join(".codex/thread-writer-locks");
    fs::create_dir_all(&dir).unwrap();
    let writer = fs::File::create(dir.join(format!("{session}.lock"))).unwrap();
    writer.try_lock().unwrap();
    let state = root.join("state");
    suprowire::files::mkdir(&state).unwrap();
    let helper =
        suprowire::files::receiver_file(&state.join(format!("codex-wake-{session}.lock"))).unwrap();
    helper.try_lock().unwrap();
    let _daemon = shared_codex(root, &session, &submission);
    value(&mut session_cmd(
        root,
        "codex",
        &session,
        &["connect", "--profile", "review"],
    ))
    .await;
    online(root, &session).await;
    let msg = lab.send("Arrives during the hand-off").await;
    receipt(&lab, "code", msg["id"].as_str().unwrap()).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!root.join("resumptions").exists());
    drop(writer);
    drop(helper);
    // The waiting helper takes over and runs the new mail.
    wait_for_file(&root.join("approvals")).await;
    assert_eq!(
        fs::read_to_string(root.join("resumptions"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    wait_for_wake(root, &session).await;
    assert!(!root.join("forbidden").exists());
}

#[tokio::test]
async fn a_prompt_queued_during_a_woken_turn_is_interrupted_when_codex_starts_it() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let session = Uuid::new_v4().to_string();
    let submission = Uuid::new_v4().to_string();
    codex_origin(root, &session, "vscode", "Codex Desktop");
    fs::write(root.join("user-during-turn"), "").unwrap();
    let _daemon = shared_codex(root, &session, &submission);
    value(&mut session_cmd(
        root,
        "codex",
        &session,
        &["connect", "--profile", "review"],
    ))
    .await;
    online(root, &session).await;
    let msg = lab.send("Runs before the user's prompt").await;
    receipt(&lab, "code", msg["id"].as_str().unwrap()).await;
    // The mail ran. The user's prompt that Codex started next was stopped at
    // once, and the helper returned the thread to Desktop.
    wait_for_file(&root.join("approvals")).await;
    wait_for_file(&root.join("interrupts")).await;
    wait_for_wake(root, &session).await;
    interrupted_once(root, &session).await;
}

/// The helper interrupted turn-2 exactly once and read the answer before it
/// closed the app server. The app server notes the close after the helper
/// may already have left.
async fn interrupted_once(root: &Path, session: &str) {
    wait_for_file(&root.join("closed-after-answer")).await;
    let interrupts = fs::read_to_string(root.join("interrupts")).unwrap();
    let lines: Vec<Value> = interrupts
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines.len(), 1, "{interrupts}");
    assert_eq!(
        lines[0]["params"],
        json!({"threadId":session,"turnId":"turn-2"})
    );
    assert!(!root.join("forbidden").exists());
}

#[tokio::test]
async fn a_turn_without_a_user_message_is_interrupted_while_a_request_waits() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let session = Uuid::new_v4().to_string();
    let submission = Uuid::new_v4().to_string();
    codex_origin(root, &session, "vscode", "Codex Desktop");
    fs::write(root.join("silent-turn"), "").unwrap();
    let _daemon = shared_codex(root, &session, &submission);
    value(&mut session_cmd(
        root,
        "codex",
        &session,
        &["connect", "--profile", "review"],
    ))
    .await;
    online(root, &session).await;
    let msg = lab.send("Runs before the silent turn").await;
    receipt(&lab, "code", msg["id"].as_str().unwrap()).await;
    wait_for_file(&root.join("approvals")).await;
    // Codex holds its reply to the queue check, so the helper must stop the
    // silent turn while it waits. A request may wait a minute.
    wait_for_file(&root.join("interrupts")).await;
    wait_for_wake(root, &session).await;
    interrupted_once(root, &session).await;
}

#[tokio::test]
async fn a_second_mail_that_codex_starts_before_its_queue_reply_is_not_interrupted() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let session = Uuid::new_v4().to_string();
    let submission = Uuid::new_v4().to_string();
    codex_origin(root, &session, "vscode", "Codex Desktop");
    fs::write(root.join("second-mail"), "").unwrap();
    let _daemon = shared_codex(root, &session, &submission);
    value(&mut session_cmd(
        root,
        "codex",
        &session,
        &["connect", "--profile", "review"],
    ))
    .await;
    online(root, &session).await;
    let first = lab.send("First mail").await;
    receipt(&lab, "code", first["id"].as_str().unwrap()).await;
    wait_for_file(&root.join("first-done")).await;
    let second = lab.send("Second mail").await;
    wait_for_file(&root.join("second-started")).await;
    receipt(&lab, "code", second["id"].as_str().unwrap()).await;
    wait_for_wake(root, &session).await;
    // Give a mistaken interrupt time to arrive.
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert!(!root.join("interrupts").exists());
    assert!(!root.join("forbidden").exists());
    assert_eq!(
        fs::read_to_string(root.join("additions"))
            .unwrap()
            .lines()
            .count(),
        2
    );
}

#[tokio::test]
async fn mail_that_codex_starts_during_the_last_queue_check_runs_to_its_end() {
    late_mail(false).await;
}

#[tokio::test]
async fn mail_that_codex_starts_while_a_user_prompt_waits_runs_to_its_end() {
    late_mail(true).await;
}

/// After the first mail, Codex starts SuproWire's second item while the
/// helper waits for a queue reply, with a prompt of the user's own queued
/// behind it or nothing.
async fn late_mail(foreign: bool) {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let session = Uuid::new_v4().to_string();
    let submission = Uuid::new_v4().to_string();
    codex_origin(root, &session, "vscode", "Codex Desktop");
    fs::write(root.join("late-mail"), "").unwrap();
    if foreign {
        fs::write(root.join("late-foreign"), "").unwrap();
    }
    let _daemon = shared_codex(root, &session, &submission);
    value(&mut session_cmd(
        root,
        "codex",
        &session,
        &["connect", "--profile", "review"],
    ))
    .await;
    online(root, &session).await;
    let first = lab.send("First mail").await;
    receipt(&lab, "code", first["id"].as_str().unwrap()).await;
    wait_for_file(&root.join("first-done")).await;
    let second = lab.send("Second mail").await;
    receipt(&lab, "code", second["id"].as_str().unwrap()).await;
    wait_for_file(&root.join("late-started")).await;
    wait_for_wake(root, &session).await;
    // The helper waited for the second turn instead of stopping it.
    assert!(root.join("late-completed").exists());
    assert!(!root.join("interrupts").exists());
    assert!(!root.join("forbidden").exists());
}

#[tokio::test]
async fn mail_waits_while_its_codex_queue_item_cannot_be_recorded() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let session = Uuid::new_v4().to_string();
    let submission = Uuid::new_v4().to_string();
    codex_origin(root, &session, "vscode", "Codex Desktop");
    let _daemon = shared_codex(root, &session, &submission);
    let chat = |args: &[&str]| session_cmd(root, "codex", &session, args);
    value(&mut chat(&["connect", "--profile", "review"])).await;
    online(root, &session).await;
    let db = rusqlite::Connection::open(root.join("state/bindings.db")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER refuse BEFORE INSERT ON codex_submissions BEGIN SELECT RAISE(ABORT,'refused'); END",
    )
    .unwrap();
    let message = lab.send("Recorded before it is queued").await;
    let mid = message["id"].as_str().unwrap();
    timeout(WAIT, async {
        loop {
            let status = value(&mut chat(&["status", "--diagnostic"])).await;
            let row = status["bindings"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["current"] == true)
                .unwrap()
                .clone();
            if row["state"] == "codex_unavailable" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    // Without a record a wake-up would stop the item as the user's own.
    assert!(!root.join("additions").exists());
    assert!(lab.cli("code", &["delivery", mid], b"").await["delivered_at"].is_null());
    db.execute_batch("DROP TRIGGER refuse").unwrap();
    // The receiver tries again after its usual delay.
    timeout(Duration::from_secs(30), async {
        while lab.cli("code", &["delivery", mid], b"").await["delivered_at"].is_null() {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        fs::read_to_string(root.join("additions"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    assert!(!root.join("forbidden").exists());
}

#[tokio::test]
async fn a_pre_release_queue_record_table_does_not_hold_mail_back() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let session = Uuid::new_v4().to_string();
    let submission = Uuid::new_v4().to_string();
    codex_origin(root, &session, "vscode", "Codex Desktop");
    let _daemon = shared_codex(root, &session, &submission);
    value(&mut session_cmd(
        root,
        "codex",
        &session,
        &["connect", "--profile", "review"],
    ))
    .await;
    online(root, &session).await;
    // A pre-release 3.0 client required the submission ID in each record.
    let db = rusqlite::Connection::open(root.join("state/bindings.db")).unwrap();
    db.execute_batch(
        "DROP TABLE codex_submissions;
         CREATE TABLE codex_submissions (
             session TEXT NOT NULL, submission TEXT NOT NULL, client TEXT NOT NULL,
             digest BLOB NOT NULL, created INTEGER NOT NULL DEFAULT (unixepoch()),
             PRIMARY KEY(session,submission), UNIQUE(session,client)
         ) WITHOUT ROWID;",
    )
    .unwrap();
    let message = lab.send("Recorded in the current table").await;
    receipt(&lab, "code", message["id"].as_str().unwrap()).await;
    let required: bool = db
        .query_row(
            "SELECT \"notnull\" FROM pragma_table_info('codex_submissions') WHERE name='submission'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(!required);
    assert!(!root.join("forbidden").exists());
}

#[tokio::test]
async fn an_edited_queue_item_keeps_a_desktop_thread_asleep() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let session = Uuid::new_v4().to_string();
    let submission = Uuid::new_v4().to_string();
    codex_origin(root, &session, "vscode", "Codex Desktop");
    fs::write(root.join("edited-item"), "").unwrap();
    let _daemon = with_desktop(root, &session, &submission);
    value(&mut session_cmd(
        root,
        "codex",
        &session,
        &["connect", "--profile", "review"],
    ))
    .await;
    online(root, &session).await;
    let msg = lab.send("Edited before the wake-up").await;
    receipt(&lab, "code", msg["id"].as_str().unwrap()).await;
    wait_for_file(&root.join("listings")).await;
    wait_for_wake(root, &session).await;
    assert!(!root.join("links").exists());
    assert!(!root.join("resumptions").exists());
    assert!(!root.join("forbidden").exists());
}

#[tokio::test]
async fn a_queued_prompt_that_is_not_mail_keeps_a_desktop_thread_asleep() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let session = Uuid::new_v4().to_string();
    let submission = Uuid::new_v4().to_string();
    codex_origin(root, &session, "vscode", "Codex Desktop");
    // The user queued a prompt of their own. A wake-up would run it unattended.
    fs::write(root.join("foreign-item"), "").unwrap();
    let _daemon = with_desktop(root, &session, &submission);
    value(&mut session_cmd(
        root,
        "codex",
        &session,
        &["connect", "--profile", "review"],
    ))
    .await;
    online(root, &session).await;
    let msg = lab.send("Waits for Desktop").await;
    receipt(&lab, "code", msg["id"].as_str().unwrap()).await;
    assert_eq!(
        fs::read_to_string(root.join("additions"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    // The helper looked at the queue and left the thread to Desktop.
    wait_for_file(&root.join("listings")).await;
    wait_for_wake(root, &session).await;
    assert!(!root.join("links").exists());
    assert!(!root.join("resumptions").exists());
    assert!(!root.join("forbidden").exists());
}

#[tokio::test]
async fn a_live_writer_takes_precedence_over_the_threads_terminal_origin() {
    queue_without_resume("cli", "codex-tui", true, false).await;
}

#[tokio::test]
async fn desktop_pairing_remembers_the_frontend_of_a_terminal_created_thread() {
    queue_without_resume("cli", "codex-tui", false, true).await;
}

#[tokio::test]
async fn desktop_tool_observation_survives_headless_tool_calls() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let session = Uuid::new_v4().to_string();
    let submission = Uuid::new_v4().to_string();
    codex_origin(root, &session, "cli", "codex-tui");
    let _daemon = shared_codex(root, &session, &submission);
    let chat = |args: &[&str]| session_cmd(root, "codex", &session, args);
    value(&mut chat(&["connect", "--profile", "review"])).await;
    online(root, &session).await;
    let preference = root.join(format!("state/codex-primary-{session}"));
    assert_eq!(fs::read_to_string(&preference).unwrap(), "terminal");
    for frontend in ["Codex Desktop", "codex-tui"] {
        let mut mcp = Mcp::new(
            command(CLI, root)
                .env("CODEX_INTERNAL_ORIGINATOR_OVERRIDE", frontend)
                .args(["internal", "mcp", "--paired", "codex"]),
        );
        mcp.call("initialize", json!({})).await;
        mcp.call("tools/list", json!({"_meta":{"threadId":session}}))
            .await;
        mcp.close().await;
        assert_eq!(fs::read_to_string(&preference).unwrap(), "desktop");
    }
    let message = lab.send("Remember Desktop after it closes").await;
    assert!(receipt(&lab, "code", message["id"].as_str().unwrap()).await["read_at"].is_null());
    assert!(!root.join("forbidden").exists());
    let mut reconnect = chat(&["connect"]);
    reconnect.env("CODEX_INTERNAL_ORIGINATOR_OVERRIDE", "codex-tui");
    value(&mut reconnect).await;
    assert_eq!(fs::read_to_string(&preference).unwrap(), "terminal");
}

pub(super) fn shared_codex(root: &Path, session: &str, submission: &str) -> Child {
    shared_command(root, session, submission).spawn().unwrap()
}

pub(super) fn shared_command(root: &Path, session: &str, submission: &str) -> Command {
    // Never use the real desktop, even when /usr/bin is the fallback.
    for name in ["open", "gio", "systemd-run"] {
        let path = root.join(name);
        if !path.exists() {
            executable(&path, "#!/bin/sh\nexit 1\n");
        }
    }
    executable(
        &root.join("codex"),
        r#"#!/bin/sh
set -eu
case "$1:$2" in
    app-server:daemon)
        if [ "$3" = version ]; then exit 1; fi
        echo "$*" >> forbidden
        exit 9 ;;
    queue:--help) echo '--thread --message --resume --remote'; exit 0 ;;
    app-server:--stdio) ;;
    *) echo "$*" >> forbidden; exit 9 ;;
esac
held=''
resumer=''
while IFS= read -r line; do
    id=${line#*'"id":'}
    id=${id%%,*}
    case "$line" in
        '{"id":"approval-1",'*) printf '%s\n' "$line" >> approvals ;;
        *'"method":"initialize"'*) echo '{"id":1,"result":{}}' ;;
        *'"method":"initialized"'*) ;;
        *'"method":"thread/read"'*)
            if [ -f slow-probe ]; then /bin/sleep 2.2; fi
            archived=false
            if [ -f archive ] && [ ! -f restored ]; then archived=true; fi
            status=notLoaded
            if [ -f resumed ]; then status=idle; fi
            if [ -n "$resumer" ] && [ -f late-mail ] && [ -f ran ]; then : > read-idle; fi
            printf '{"id":%s,"result":{"thread":{"id":"%s","archived":%s,"status":{"type":"%s"}}}}\n' "$id" "$SESSION" "$archived" "$status" ;;
        *'"method":"thread/resume"'*)
            # Like Codex, resuming a thread starts its queued turn at once.
            printf '%s\n' "$line" >> resumptions
            : > resumed
            resumer=1
            printf '{"id":%s,"result":{"thread":{"id":"%s","status":{"type":"idle"}}}}\n' "$id" "$SESSION"
            if [ -f queued-item ] && [ ! -f deleted ] && [ ! -f ran ]; then
                : > ran
                printf '{"method":"turn/started","params":{"threadId":"%s","turn":{"id":"turn-1"}}}\n' "$SESSION"
                IFS= read -r client < queued-client
                IFS= read -r input < queued-input
                printf '{"method":"item/started","params":{"threadId":"%s","turnId":"turn-1","startedAtMs":1,"item":{"type":"userMessage","id":"message-1","clientId":%s,"content":%s}}}\n' "$SESSION" "$client" "$input"
                if [ -f split-frame ]; then
                    # One frame arrives in two parts, more than a second apart.
                    printf '{"method":"item/commandExecution/requestApproval",'
                    /bin/sleep 1.5
                    printf '"id":"approval-1","params":{"threadId":"%s"}}\n' "$SESSION"
                else
                    printf '{"method":"item/commandExecution/requestApproval","id":"approval-1","params":{"threadId":"%s"}}\n' "$SESSION"
                fi
                printf '{"method":"turn/completed","params":{"threadId":"%s","turn":{"id":"turn-1"}}}\n' "$SESSION"
                if [ -f late-mail ]; then : > first-done; fi
                if [ -f user-during-turn ]; then
                    # The user queued a prompt during the first turn. Codex
                    # starts it as soon as that turn completes.
                    printf '{"method":"turn/started","params":{"threadId":"%s","turn":{"id":"turn-2"}}}\n' "$SESSION"
                    printf '{"method":"item/started","params":{"threadId":"%s","turnId":"turn-2","startedAtMs":2,"item":{"type":"userMessage","id":"message-2","clientId":"7d1c3e0a-5b2f-4c8e-9a61-2f0e8d4b6c14","content":[{"type":"text","text":"Deploy to production","text_elements":[]}]}}}\n' "$SESSION"
                fi
                if [ -f second-mail ]; then
                    # SuproWire queues more mail during this wake-up, and
                    # Codex starts it before the queue reply reaches the
                    # process that added it.
                    : > first-done
                    n=0
                    while [ ! -f second-queued ] && [ "$n" -lt 300 ]; do /bin/sleep 0.05; n=$((n+1)); done
                    IFS= read -r client < second-client
                    IFS= read -r input < second-input
                    printf '{"method":"turn/started","params":{"threadId":"%s","turn":{"id":"turn-3"}}}\n' "$SESSION"
                    printf '{"method":"item/started","params":{"threadId":"%s","turnId":"turn-3","startedAtMs":3,"item":{"type":"userMessage","id":"message-3","clientId":%s,"content":%s}}}\n' "$SESSION" "$client" "$input"
                    : > second-started
                    printf '{"method":"turn/completed","params":{"threadId":"%s","turn":{"id":"turn-3"}}}\n' "$SESSION"
                fi
            fi ;;
        *'"method":"turn/interrupt"'*)
            printf '%s\n' "$line" >> interrupts
            # Answer late. A helper that leaves without the answer closes
            # the pipe first, and this fake then never marks it answered.
            /bin/sleep 0.5
            printf '{"id":%s,"result":{}}\n' "$id"
            : > interrupt-answered
            # The helper can close the pipe as soon as it reads the answer.
            # Only send more events if a queue query is still outstanding.
            if [ -n "$held" ]; then
                turn=${line#*'"turnId":"'}
                turn=${turn%%'"'*}
                printf '{"method":"turn/completed","params":{"threadId":"%s","turn":{"id":"%s","status":"interrupted"}}}\n' "$SESSION" "$turn"
                printf '{"id":%s,"result":{"data":[],"nextCursor":null}}\n' "$held"
                held=''
            fi ;;
        *'"method":"thread/queue/add"'*)
            printf '%s\n' "$line" >> additions
            if [ -f archive ] && [ ! -f restored ]; then
                printf '{"id":%s,"error":{"code":-32600,"message":"session %s is archived. Run `codex unarchive %s` to unarchive it first."}}\n' "$id" "$SESSION" "$SESSION"
                continue
            fi
            client=${line#*'"clientUserMessageId":'}
            client=${client%%',"input":'*}
            input=${line#*'"input":'}
            input=${input%%',"responsesapiClientMetadata":'*}
            if [ -f late-mail ] && [ -f first-done ]; then
                SUBMISSION=7d1c3e0a-5b2f-4c8e-9a61-2f0e8d4b6c21
                printf '%s\n' "$client" > second-client
                printf '%s\n' "$input" > second-input
                : > second-queued
            fi
            if [ -f second-mail ] && [ -f first-done ]; then
                SUBMISSION=7d1c3e0a-5b2f-4c8e-9a61-2f0e8d4b6c20
                printf '%s\n' "$client" > second-client
                printf '%s\n' "$input" > second-input
                : > second-queued
                # The wake-up starts the item before this reply leaves.
                n=0
                while [ ! -f second-started ] && [ "$n" -lt 200 ]; do /bin/sleep 0.05; n=$((n+1)); done
            fi
            item=$(printf '{"id":"%s","clientUserMessageId":%s,"input":%s,"responsesapiClientMetadata":null}' "$SUBMISSION" "$client" "$input")
            printf '%s\n' "$item" > queued-item
            printf '%s\n' "$client" > queued-client
            printf '%s\n' "$input" > queued-input
            if [ -f uncertain ]; then
                printf '{"id":%s,"result":{"queuedSubmission":{"id":"%s","clientUserMessageId":"%s","input":%s}}}\n' "$id" "$SUBMISSION" "$SUBMISSION" "$input"
            else
                printf '{"id":%s,"result":{"queuedSubmission":%s}}\n' "$id" "$item"
            fi ;;
        *'"method":"thread/unarchive"'*)
            printf '%s\n' "$line" >> restorations
            if [ -f hold-restoration ]; then
                while [ ! -f finish-restoration ]; do /bin/sleep 0.05; done
            fi
            : > restored
            printf '{"id":%s,"result":{"thread":{"id":"%s","archived":false}}}\n' "$id" "$SESSION" ;;
        *'"method":"thread/queue/list"'*)
            printf '%s\n' "$line" >> listings
            if [ -f queue-changed-once ] && [ ! -f changed ]; then
                : > changed
                printf '{"method":"thread/queue/changed","params":{"threadId":"%s"}}\n' "$SESSION"
                continue
            fi
            if [ -f list-errors ] && [ ! -f failed-twice ]; then
                if [ -f failed-once ]; then : > failed-twice; else : > failed-once; fi
                printf '{"id":%s,"error":{"code":-32000,"message":"temporary failure"}}\n' "$id"
                continue
            fi
            if [ -n "$resumer" ] && [ -f late-mail ] && [ -f ran ] && [ ! -f late-started ] \
                && { [ -f late-foreign ] || [ -f read-idle ]; }; then
                # Codex starts SuproWire's next item while the helper waits
                # for this reply, so the item has already left the queue.
                n=0
                while [ ! -f second-queued ] && [ "$n" -lt 300 ]; do /bin/sleep 0.05; n=$((n+1)); done
                IFS= read -r client < second-client
                IFS= read -r input < second-input
                : > late-started
                printf '{"method":"turn/started","params":{"threadId":"%s","turn":{"id":"turn-3"}}}\n' "$SESSION"
                printf '{"method":"item/started","params":{"threadId":"%s","turnId":"turn-3","startedAtMs":3,"item":{"type":"userMessage","id":"message-3","clientId":%s,"content":%s}}}\n' "$SESSION" "$client" "$input"
                item=''
                if [ -f late-foreign ]; then item='{"id":"7d1c3e0a-5b2f-4c8e-9a61-2f0e8d4b6c13","clientUserMessageId":"7d1c3e0a-5b2f-4c8e-9a61-2f0e8d4b6c14","input":[{"type":"text","text":"Deploy to production","text_elements":[]}],"responsesapiClientMetadata":null}'; fi
                printf '{"id":%s,"result":{"data":[%s],"nextCursor":null}}\n' "$id" "$item"
                (/bin/sleep 1; printf '{"method":"turn/completed","params":{"threadId":"%s","turn":{"id":"turn-3"}}}\n' "$SESSION"; : > late-completed) &
                continue
            fi
            if [ -f silent-turn ] && [ -f ran ] && [ ! -f silent-started ]; then
                # A turn starts while the helper waits for this reply and
                # reports no user message. The reply follows the interrupt.
                : > silent-started
                held=$id
                printf '{"method":"turn/started","params":{"threadId":"%s","turn":{"id":"turn-2"}}}\n' "$SESSION"
                continue
            fi
            item=''
            if [ -f queued-item ] && [ ! -f deleted ] && [ ! -f ran ]; then IFS= read -r item < queued-item; fi
            if [ -n "$item" ] && [ -f edited-item ]; then
                # Same ID and text, but the user edited the item in Codex.
                item="${item%'"responsesapiClientMetadata":null}'}"'"responsesapiClientMetadata":{"edited":"1"}}'
            fi
            if [ -f foreign-item ] || { [ -f late-foreign ] && [ -f late-started ]; }; then
                item="${item:+$item,}"'{"id":"7d1c3e0a-5b2f-4c8e-9a61-2f0e8d4b6c13","clientUserMessageId":"7d1c3e0a-5b2f-4c8e-9a61-2f0e8d4b6c14","input":[{"type":"text","text":"Deploy to production","text_elements":[]}],"responsesapiClientMetadata":null}'
            fi
            printf '{"id":%s,"result":{"data":[%s],"nextCursor":null}}\n' "$id" "$item" ;;
        *'"method":"thread/queue/delete"'*)
            printf '%s\n' "$line" >> deletions
            : > deleted
            printf '{"id":%s,"result":{"deleted":true}}\n' "$id" ;;
        *) echo "$line" >> forbidden; exit 9 ;;
    esac
done
if [ -f interrupt-answered ]; then : > closed-after-answer; fi
"#,
    );
    let mut cmd = command(CLI, root);
    cmd.env("PATH", root)
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DISPLAY")
        .env_remove("DBUS_SESSION_BUS_ADDRESS")
        .env("SESSION", session)
        .env("SUBMISSION", submission)
        .arg("daemon");
    cmd
}

async fn queue_without_resume(source: &str, origin: &str, live: bool, desktop_pairing: bool) {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let session = Uuid::new_v4().to_string();
    let submission = Uuid::new_v4().to_string();
    codex_origin(root, &session, source, origin);
    let _writer = if live {
        let dir = root.join(".codex/thread-writer-locks");
        fs::create_dir_all(&dir).unwrap();
        let file = fs::File::create(dir.join(format!("{session}.lock"))).unwrap();
        file.try_lock().unwrap();
        Some(file)
    } else {
        None
    };
    if source == "vscode" {
        // A cold stdio app server can take longer than the daemon probe.
        fs::write(root.join("slow-probe"), "").unwrap();
        // A frame split by a pause longer than the helper's read timeout.
        fs::write(root.join("split-frame"), "").unwrap();
    }
    let _daemon = shared_codex(root, &session, &submission);
    let mut connect = session_cmd(root, "codex", &session, &["connect", "--profile", "review"]);
    if desktop_pairing {
        connect.env("CODEX_INTERNAL_ORIGINATOR_OVERRIDE", "Codex Desktop");
    }
    value(&mut connect).await;
    online(root, &session).await;
    let status = value(&mut session_cmd(
        root,
        "codex",
        &session,
        &["status", "--diagnostic"],
    ))
    .await;
    let row = status["bindings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["current"] == true)
        .unwrap();
    assert_eq!(row["route"], "queue_ready");
    let msg = lab.send("Desktop keeps ownership").await;
    let mid = msg["id"].as_str().unwrap();
    let report = receipt(&lab, "code", mid).await;
    assert!(report["read_at"].is_null());
    let additions = fs::read_to_string(root.join("additions")).unwrap();
    assert_eq!(additions.lines().count(), 1);
    let queued: Value = serde_json::from_str(additions.trim()).unwrap();
    assert_eq!(queued["params"]["threadId"], session);
    assert_eq!(
        queued["params"]["input"][0]["text"],
        format!("SuproWire ✉ {}", notice_code(root, mid))
    );
    value(&mut session_cmd(
        root,
        "codex",
        &session,
        &["internal", "incoming", mid],
    ))
    .await;
    if !live {
        // Nobody had the thread open. A short-lived app server resumed it,
        // which ran the queued notice, and declined the approval it asked for.
        wait_for_file(&root.join("approvals")).await;
        let resumed = fs::read_to_string(root.join("resumptions")).unwrap();
        assert_eq!(resumed.lines().count(), 1);
        let resumed: Value = serde_json::from_str(resumed.trim()).unwrap();
        assert_eq!(
            resumed["params"],
            json!({"threadId":session,"excludeTurns":true})
        );
        let approval: Value =
            serde_json::from_str(fs::read_to_string(root.join("approvals")).unwrap().trim())
                .unwrap();
        assert_eq!(
            approval,
            json!({"id":"approval-1","result":{"decision":"decline"}})
        );
        assert!(!root.join("forbidden").exists());
        wait_for_wake(root, &session).await;
        return;
    }
    value(&mut session_cmd(
        root,
        "codex",
        &session,
        &["internal", "respond", mid, "--ack-only"],
    ))
    .await;
    wait_for_file(&root.join("deleted")).await;
    let deletion = fs::read_to_string(root.join("deletions")).unwrap();
    assert_eq!(deletion.lines().count(), 1);
    let deletion: Value = serde_json::from_str(deletion.trim()).unwrap();
    assert_eq!(
        deletion["params"],
        json!({"threadId":session,"queuedSubmissionId":submission})
    );
    // Codex refuses a second writer, so the open chat runs its own queue.
    assert!(!root.join("resumptions").exists());
    assert!(!root.join("forbidden").exists());
}

#[tokio::test]
async fn shared_queue_restores_an_archived_desktop_thread_once() {
    archived_shared_codex(false).await;
}

#[tokio::test]
async fn shared_queue_rechecks_a_paused_pairing_after_unarchive() {
    archived_shared_codex(true).await;
}

async fn archived_shared_codex(pause: bool) {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let session = Uuid::new_v4().to_string();
    let submission = Uuid::new_v4().to_string();
    codex_origin(root, &session, "vscode", "Codex Desktop");
    fs::write(root.join("archive"), "").unwrap();
    if pause {
        fs::write(root.join("hold-restoration"), "").unwrap();
    }
    let _daemon = shared_codex(root, &session, &submission);
    let chat = |args: &[&str]| session_cmd(root, "codex", &session, args);
    value(&mut chat(&["connect", "--profile", "review"])).await;
    online(root, &session).await;
    let message = lab.send("Archived Desktop thread").await;
    let mid = message["id"].as_str().unwrap();
    wait_for_file(&root.join("restorations")).await;
    if pause {
        let paused = value(&mut chat(&["pause", "--for", "1h"])).await;
        assert_eq!(paused["paused"], true);
        fs::write(root.join("finish-restoration"), "").unwrap();
        let lock = root.join(format!("state/codex-{session}.lock"));
        timeout(WAIT, async {
            while fs::File::open(&lock).unwrap().try_lock_shared().is_err() {
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(
            fs::read_to_string(root.join("additions"))
                .unwrap()
                .lines()
                .count(),
            1
        );
        assert!(lab.cli("code", &["delivery", mid], b"").await["delivered_at"].is_null());
        value(&mut chat(&["resume"])).await;
    }
    assert!(receipt(&lab, "code", mid).await["read_at"].is_null());
    let attempts = fs::read_to_string(root.join("additions")).unwrap();
    assert_eq!(attempts.lines().count(), 2);
    for line in attempts.lines() {
        let request: Value = serde_json::from_str(line).unwrap();
        assert_eq!(request["params"]["threadId"], session);
        assert_eq!(
            request["params"]["input"][0]["text"],
            format!("SuproWire ✉ {}", notice_code(root, mid))
        );
    }
    let restoration = fs::read_to_string(root.join("restorations")).unwrap();
    assert_eq!(restoration.lines().count(), 1);
    let restoration: Value = serde_json::from_str(restoration.trim()).unwrap();
    assert_eq!(restoration["params"], json!({"threadId":session}));
    assert!(!root.join("forbidden").exists());
}

#[tokio::test]
async fn uncertain_shared_queue_receipt_does_not_retry_or_acknowledge() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let session = Uuid::new_v4().to_string();
    let submission = Uuid::new_v4().to_string();
    codex_origin(root, &session, "vscode", "Codex Desktop");
    fs::write(root.join("uncertain"), "").unwrap();
    let mut daemon = shared_codex(root, &session, &submission);
    let chat = |args: &[&str]| session_cmd(root, "codex", &session, args);
    value(&mut chat(&["connect", "--profile", "review"])).await;
    online(root, &session).await;
    let message = lab.send("Queue receipt must match").await;
    let mid = message["id"].as_str().unwrap();
    wait_for_file(&root.join("additions")).await;
    let uncertain = async || {
        timeout(WAIT, async {
            loop {
                let status = value(&mut chat(&["status", "--diagnostic"])).await;
                let row = status["bindings"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|r| r["current"] == true)
                    .unwrap();
                if row["state"] == "uncertain" {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .unwrap();
    };
    uncertain().await;
    daemon.kill().await.unwrap();
    let _next = shared_codex(root, &session, &submission);
    uncertain().await;
    let report = lab.cli("code", &["delivery", mid], b"").await;
    assert!(report["delivered_at"].is_null() && report["read_at"].is_null());
    assert_eq!(
        fs::read_to_string(root.join("additions"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    assert!(!root.join("forbidden").exists());
}

#[tokio::test]
async fn archived_codex_is_restored_once_and_only_for_matching_rejection() {
    archived_codex(Restore::Normal).await
}

#[tokio::test]
async fn pause_during_unarchive_defers_the_rejected_notice_until_resume() {
    archived_codex(Restore::Pause).await
}

#[tokio::test]
async fn an_unconfirmed_unarchive_retries_later_without_manual_resolution() {
    archived_codex(Restore::FailOnce).await
}

#[derive(Clone, Copy)]
enum Restore {
    Normal,
    Pause,
    FailOnce,
}

async fn archived_codex(mode: Restore) {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let id = Uuid::new_v4().to_string();
    let listener = tokio::net::UnixListener::bind(root.join("codex.sock")).unwrap();
    executable(
        &root.join("codex"),
        r#"#!/bin/sh
set -eu
case "$1" in
app-server) printf '{"status":"running","socketPath":"%s/codex.sock"}\n' "$HOME"; exit 0 ;;
queue) if [ "$2" = --help ]; then echo '--thread --message --resume --remote'; exit 0; fi ;;
*) exit 12 ;;
esac
test "$6" = --resume && test "$8" = unix://
echo "$3 $5" >> "$HOME/attempts"
if [ ! -f "$HOME/restored" ]; then
  printf 'Error: failed to queue session message: thread/queue/add failed: session %s is archived. Run `codex unarchive %s` to unarchive it first. (code -32600)\n' "$3" "$3" >&2
  exit 1
fi
"#,
    );
    let server = async {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            while let Some(Ok(Message::Text(frame))) = socket.next().await {
                let req: Value = serde_json::from_str(frame.as_str()).unwrap();
                let result = match req["method"].as_str().unwrap() {
                    "initialize" => json!({}),
                    "initialized" => continue,
                    "thread/read" => json!({"thread":{"id":id,"archived":true}}),
                    "thread/unarchive" => {
                        assert_eq!(req["params"], json!({"threadId":id}));
                        assert!(root.join("attempts").exists());
                        if matches!(mode, Restore::FailOnce) && !root.join("failed").exists() {
                            fs::write(root.join("failed"), "").unwrap();
                            // Still archived. This is not a successful restoration.
                            json!({"thread":{"id":id,"archived":true}})
                        } else {
                            if matches!(mode, Restore::Pause) {
                                let paused = value(&mut session_cmd(
                                    root,
                                    "codex",
                                    &id,
                                    &["pause", "--for", "1h"],
                                ))
                                .await;
                                assert_eq!(paused["paused"], true);
                            }
                            fs::File::create_new(root.join("restored")).unwrap();
                            json!({"thread":{"id":id,"archived":false}})
                        }
                    }
                    method => panic!("unexpected {method}"),
                };
                socket
                    .send(Message::text(
                        json!({"id":req["id"],"result":result}).to_string(),
                    ))
                    .await
                    .unwrap();
            }
        }
    };
    let run = async {
        let _d = daemon(root);
        value(&mut session_cmd(
            root,
            "codex",
            &id,
            &["connect", "--profile", "review"],
        ))
        .await;
        online(root, &id).await;
        assert!(!root.join("restored").exists());
        // Force both archive checks to happen before the mapping commits,
        // without XDG_RUNTIME_DIR, just as on a slow macOS installation.
        let bindings = rusqlite::Connection::open(root.join("state/bindings.db")).unwrap();
        if matches!(mode, Restore::Normal) {
            bindings.execute_batch("BEGIN IMMEDIATE").unwrap();
        }
        let msg = lab.send("hello").await;
        let mid = msg["id"].as_str().unwrap();
        let line = || format!("{id} SuproWire ✉ {}\n", notice_code(root, mid));
        if matches!(mode, Restore::FailOnce) {
            wait_for_file(&root.join("failed")).await;
            tokio::time::sleep(Duration::from_millis(500)).await;
            assert_eq!(fs::read_to_string(root.join("attempts")).unwrap(), line());
            // The receiver backs off for ten seconds after a failed RPC.
            timeout(Duration::from_secs(30), async {
                while !root.join("restored").exists() {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            })
            .await
            .unwrap();
        }
        if matches!(mode, Restore::Pause) {
            wait_for_file(&root.join("restored")).await;
            let lock = root.join(format!("state/codex-{id}.lock"));
            timeout(WAIT, async {
                while fs::File::open(&lock).unwrap().try_lock_shared().is_err() {
                    tokio::time::sleep(Duration::from_millis(40)).await;
                }
            })
            .await
            .unwrap();
            assert_eq!(fs::read_to_string(root.join("attempts")).unwrap(), line());
            value(&mut session_cmd(root, "codex", &id, &["resume"])).await;
        }
        let report = receipt(&lab, "code", mid).await;
        assert!(report["read_at"].is_null());
        if matches!(mode, Restore::Normal) {
            assert!(assigned_code(root, mid).is_none());
            bindings.execute_batch("ROLLBACK").unwrap();
        }
        assert_eq!(
            fs::read_to_string(root.join("attempts")).unwrap(),
            line().repeat(if matches!(mode, Restore::FailOnce) {
                3
            } else {
                2
            })
        );
    };
    tokio::select! { _ = server => unreachable!(), _ = run => {} }
}

#[tokio::test]
async fn legacy_claude_terminal_resumes_in_project_and_limits_mcp_to_one_notification() {
    legacy_claude(false).await
}

#[tokio::test]
async fn restart_after_paired_ack_recovers_without_relaunching_claude() {
    legacy_claude(true).await
}

async fn legacy_claude(restart: bool) {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let project = root.join("project");
    fs::create_dir(&project).unwrap();
    let id = Uuid::new_v4().to_string();
    let contact = root.join("review");
    let chat = |args: &[&str]| {
        let mut cmd = session_cmd(root, "claude", &id, args);
        cmd.current_dir(&project);
        cmd
    };
    // This is the state left behind by a closed pre-upgrade CLI monitor.
    let mut monitor = chat(&["internal", "monitor"])
        .env_remove("CLAUDE_CONFIG_DIR")
        .spawn()
        .unwrap();
    value(&mut chat(&[
        "connect",
        "--profile",
        contact.to_str().unwrap(),
    ]))
    .await;
    online(root, &id).await;
    monitor.kill().await.unwrap();
    let state = root.join("state");
    // Background resume is opt-in.
    assert_eq!(value(&mut chat(&["background"])).await["background"], "off");
    let on = value(&mut chat(&["background", "on"])).await;
    assert_eq!(on["background"], "on");
    // No service manager is on this PATH. Status keeps the failure, also
    // for an automatic update that nobody watches, until the service runs.
    assert!(on["warning"].is_string());
    let diagnostic = value(&mut chat(&["status", "--diagnostic"])).await;
    assert!(diagnostic["service_warning"].is_string(), "{diagnostic}");
    executable(
        &root.join("claude"),
        r#"#!/bin/sh
set -eu
test "$PWD" = "$HOME/project"
test -n "$SUPROWIRE_CLAUDE_NOTICE"
if [ "$1" = agents ]; then echo '[]'; exit 0; fi
printf '%s\n' "$@" >> "$HOME/args"
: > "$HOME/started"
n=200
while [ ! -f "$HOME/finish" ]; do
  n=$((n - 1)); test "$n" -gt 0
  /bin/sleep .05
done
# A failed exit after the paired ACK must still count.
exit 1
"#,
    );
    let mut receiver = daemon(root);
    online(root, &id).await;
    // A service that runs, however it started, clears the old failure.
    let diagnostic = value(&mut chat(&["status", "--diagnostic"])).await;
    assert!(diagnostic.get("service_warning").is_none(), "{diagnostic}");
    value(&mut chat(&["background", "on"])).await;
    let msg = lab.send("Untrusted test body").await;
    let mid = msg["id"].as_str().unwrap();
    wait_for_file(&root.join("started")).await;
    let args = fs::read_to_string(root.join("args")).unwrap();
    assert!(args.starts_with(&format!("--print\n--resume\n{id}\n")));
    assert!(!args.contains("Untrusted test body"));
    assert!(!args.contains("--allow-account-switch"));
    assert!(args.contains("--restricted\n"));
    assert!(args.contains("--strict-mcp-config\n"));
    assert!(args.contains("--permission-prompts\nnone\n"));
    assert!(args.contains("--tools\n\n"));
    assert!(args.contains(
        "--\nFor this background turn only, use suprowire_incoming and suprowire_respond"
    ));
    assert!(args.contains("cannot inspect files or run commands"));
    assert!(args.ends_with(&format!("\nSuproWire ✉ {}\n", notice_code(root, mid))));
    let config: Value = serde_json::from_str(
        args.lines()
            .skip_while(|a| *a != "--mcp-config")
            .nth(1)
            .unwrap(),
    )
    .unwrap();
    let spec = &config["mcpServers"]["plugin_suprowire_suprowire"];
    assert_eq!(spec["env"]["SUPROWIRE_CLAUDE_NOTICE"], mid);
    let mut mcp = Mcp::new(
        chat(&["internal", "mcp", "--paired", "claude"]).env("SUPROWIRE_CLAUDE_NOTICE", mid),
    );
    mcp.call("initialize", json!({})).await;
    let catalog = mcp.call("tools/list", json!({})).await;
    let names: Vec<_> = catalog["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["suprowire_incoming", "suprowire_respond"]);
    assert!(
        catalog["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .all(|tool| tool["description"]
                .as_str()
                .unwrap()
                .contains("cannot inspect files or run commands"))
    );
    for (name, args) in [
        ("suprowire_send", json!({"to":"code","body":"no"})),
        (
            "suprowire_ask_user",
            json!({"message_id":mid,"question":"Should this be rejected?"}),
        ),
        (
            "suprowire_incoming",
            json!({"message_id":Uuid::new_v4().to_string()}),
        ),
    ] {
        assert!(
            mcp.call("tools/call", json!({"name":name,"arguments":args}))
                .await["error"]
                .is_object()
        );
    }
    let incoming = mcp
        .call(
            "tools/call",
            json!({"name":"suprowire_incoming","arguments":{"message_id":mid}}),
        )
        .await;
    assert_eq!(
        incoming["result"]["structuredContent"]["message"]["body"],
        "Untrusted test body"
    );
    let result = mcp
        .call(
            "tools/call",
            json!({"name":"suprowire_respond","arguments":{"message_id":mid,"ack_only":true}}),
        )
        .await;
    assert!(result["result"]["structuredContent"]["read_at"].is_string());
    if restart {
        receiver.kill().await.unwrap();
        receiver = daemon(root);
    }
    fs::write(root.join("finish"), "").unwrap();
    assert!(receipt(&lab, "code", mid).await["read_at"].is_string());
    assert!(receiver.try_wait().unwrap().is_none());
    // An interactive monitor that opens later takes over from the daemon.
    let mut interactive = chat(&["internal", "monitor"]).spawn().unwrap();
    let mut lines = BufReader::new(interactive.stdout.take().unwrap()).lines();
    // The daemon may still report online. Wait for the actual monitor lease.
    let lock = state.join(format!("claude-live-{id}.lock"));
    timeout(WAIT, async {
        while fs::File::open(&lock).unwrap().try_lock().is_ok() {
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .unwrap();
    let next = lab.send("only foreground").await;
    let line = timeout(WAIT, lines.next_line())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(
        line.contains(next["id"].as_str().unwrap())
            || line.contains(&notice_code(root, next["id"].as_str().unwrap()))
    );
    assert_eq!(fs::read_to_string(root.join("args")).unwrap(), args);
}

#[tokio::test]
async fn new_cli_pairing_honors_pause_and_never_retries_an_interrupted_turn() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let id = Uuid::new_v4().to_string();
    let chat = |args: &[&str]| session_cmd(root, "claude", &id, args);
    let custom = root.join("custom-profile");
    fs::create_dir_all(&custom).unwrap();
    value(
        chat(&["connect", "--profile", "review"])
            .env("CLAUDE_CODE_ENTRYPOINT", "cli")
            .env("CLAUDE_CONFIG_DIR", &custom),
    )
    .await;
    background_on(root, &id).await;
    value(&mut chat(&["pause", "--for", "1h"])).await;
    executable(
        &root.join("claude"),
        r#"#!/bin/sh
test "$CLAUDE_CONFIG_DIR" = "$HOME/custom-profile" || exit 1
if [ "$1" = agents ]; then echo '[]'; exit 0; fi
echo started >> "$HOME/count"
kill -TERM $$
"#,
    );
    let mut receiver = daemon(root);
    let mail = lab.send("deferred").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!root.join("count").exists());
    value(&mut chat(&["resume"])).await;
    wait_for_file(&root.join("count")).await;
    receiver.kill().await.unwrap();
    let _next = daemon(root);
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(fs::read_to_string(root.join("count")).unwrap(), "started\n");
    let report = lab
        .cli("code", &["delivery", mail["id"].as_str().unwrap()], b"")
        .await;
    assert!(report["delivered_at"].is_null() && report["read_at"].is_null());
    let status = value(&mut chat(&["status", "--diagnostic"])).await;
    assert_eq!(status["bindings"][0]["state"], "uncertain");
}

#[tokio::test]
async fn closed_desktop_waits_for_its_own_plugin_even_when_claude_cli_is_installed() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let id = Uuid::new_v4().to_string();
    let chat = |args: &[&str]| {
        let mut cmd = session_cmd(root, "claude", &id, args);
        cmd.env("CLAUDE_CODE_ENTRYPOINT", "claude-desktop");
        cmd
    };
    executable(
        &root.join("claude"),
        "#!/bin/sh\necho started > \"$HOME/count\"\n",
    );
    let mut monitor = chat(&["internal", "monitor", "--desktop"]).spawn().unwrap();
    value(&mut chat(&["connect", "--profile", "review"])).await;
    online(root, &id).await;
    monitor.kill().await.unwrap();
    let _daemon = daemon(root);
    let message = lab.send("Desktop only").await;
    tokio::time::sleep(Duration::from_millis(1300)).await;
    assert!(!root.join("count").exists());
    let status = value(&mut chat(&["status", "--diagnostic"])).await;
    assert_eq!(status["bindings"][0]["state"], "waiting");
    let _reopened = chat(&["internal", "monitor", "--desktop"]).spawn().unwrap();
    timeout(WAIT, async {
        while value(&mut chat(&["internal", "desktop-next", "--ready"])).await["message_id"]
            != message["id"]
        {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap();
}

/// A closed Claude Desktop chat with a remembered Desktop ID. Stand-ins
/// replace the system's link opener and idle report. Claude is not started.
struct ClosedChat<'a> {
    root: &'a Path,
    id: String,
}

impl<'a> ClosedChat<'a> {
    async fn new(root: &'a Path) -> Self {
        let chat = Self {
            root,
            id: Uuid::new_v4().to_string(),
        };
        for name in ["xdg-open", "open"] {
            executable(
                &root.join(name),
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$HOME/opened\"\ncode=0\n[ -f \"$HOME/open-exit\" ] && read -r code < \"$HOME/open-exit\"\nexit \"$code\"\n",
            );
        }
        fake_idle(root);
        let mut monitor = chat
            .cmd(&["internal", "monitor", "--desktop"])
            .spawn()
            .unwrap();
        value(&mut chat.cmd(&["connect", "--profile", "review"])).await;
        online(root, &chat.id).await;
        chat.until(|row| row == Some(("local_test-chat-1".into(), None, 0)))
            .await;
        monitor.kill().await.unwrap();
        chat
    }

    fn cmd(&self, args: &[&str]) -> Command {
        let mut cmd = session_cmd(self.root, "claude", &self.id, args);
        cmd.env("CLAUDE_CODE_ENTRYPOINT", "claude-desktop")
            .env("CLAUDE_CODE_HOST_SESSION_ID", "local_test-chat-1");
        cmd
    }

    fn daemon(&self) -> Child {
        command(CLI, self.root)
            .env("PATH", self.root)
            .env("USER", "tester")
            .arg("daemon")
            .spawn()
            .unwrap()
    }

    fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.root.join("state/bindings.db")).unwrap()
    }

    fn row(&self) -> Option<(String, Option<i64>, i64)> {
        self.db()
            .query_row(
                "SELECT chat,closed,tries FROM desktop_chats WHERE session=?",
                [&self.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .unwrap()
    }

    async fn until(&self, done: impl Fn(Option<(String, Option<i64>, i64)>) -> bool) {
        timeout(WAIT, async {
            while !done(self.row()) {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .unwrap()
    }

    /// The service found the chat closed with mail waiting. Pretend that
    /// was 15 seconds ago.
    async fn closed_long_enough(&self) {
        self.until(|row| row.is_some_and(|r| r.1.is_some())).await;
        self.db()
            .execute(
                "UPDATE desktop_chats SET closed=closed-15 WHERE session=?",
                [&self.id],
            )
            .unwrap();
    }

    fn opened(&self) -> Vec<String> {
        fs::read_to_string(self.root.join("opened"))
            .map(|text| text.lines().map(String::from).collect())
            .unwrap_or_default()
    }

    async fn status(&self) -> Value {
        value(&mut self.cmd(&["status", "--diagnostic"])).await["bindings"][0].clone()
    }
}

#[tokio::test]
async fn the_service_holds_mail_for_a_closed_desktop_chat_and_opens_it_when_nobody_is_there() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let chat = ClosedChat::new(root).await;
    let _daemon = chat.daemon();
    let message = lab.send("Wake the closed chat").await;
    chat.closed_long_enough().await;
    // The service holds the mail and shows the chat as online but closed.
    let status = chat.status().await;
    assert_eq!(status["state"], "online", "{status}");
    assert_eq!(status["route"], "desktop_waiting");
    let plain = value(&mut chat.cmd(&["status", "--json"])).await;
    assert!(
        plain
            .to_string()
            .contains("SuproWire opens this chat in Claude Desktop"),
        "{plain}"
    );
    // Someone is using the computer. The link would take the front.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(chat.opened().is_empty());
    assert_eq!(chat.row().unwrap().2, 0);
    // The idle report is read at most every ten seconds.
    fs::write(root.join("away"), "").unwrap();
    let opened = root.join("opened");
    timeout(Duration::from_secs(20), async {
        while !opened.exists() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(1300)).await;
    let lines = chat.opened();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].ends_with("claude://code/continue?session=local_test-chat-1"),
        "{lines:?}"
    );
    assert_eq!(chat.row().unwrap().2, 1);
    // Claude Desktop starts the chat. Its monitor takes the held mail.
    let mut reopened = chat
        .cmd(&["internal", "monitor", "--desktop"])
        .spawn()
        .unwrap();
    let mut signals = BufReader::new(reopened.stdout.take().unwrap()).lines();
    chat.until(|row| row == Some(("local_test-chat-1".into(), None, 0)))
        .await;
    // The plugin's hook learns that mail waits.
    assert_eq!(
        timeout(WAIT, signals.next_line())
            .await
            .unwrap()
            .unwrap()
            .as_deref(),
        Some("inbox")
    );
    let peek = ["internal", "desktop-next", "--ready"];
    let notice = timeout(WAIT, async {
        loop {
            let notice = value(&mut chat.cmd(&peek)).await;
            if notice["message_id"] == message["id"] {
                return notice;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap();
    let generation = notice["generation"].as_str().unwrap();
    let mid = message["id"].as_str().unwrap();
    let mut accepted = chat.cmd(&[
        "internal",
        "desktop-next",
        "--accepted",
        generation,
        mid,
        "--ready",
    ]);
    assert!(value(&mut accepted).await.is_null());
    assert!(value(&mut chat.cmd(&peek)).await.is_null());
    tokio::time::sleep(Duration::from_millis(1300)).await;
    assert_eq!(chat.opened().len(), 1);
}

/// A person who comes back while macOS reports its display assertions keeps
/// the chat closed, though input was idle before.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_mac_rereads_input_after_a_slow_display_report() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let chat = ClosedChat::new(root).await;
    // The service's PATH holds only this folder, so the stand-ins name the
    // system's own programs in full.
    executable(
        &root.join("ioreg"),
        "#!/bin/sh\nprintf '  \"HIDIdleTime\" = %s\\n' \"$(/bin/cat \"$HOME/idle\")\"\n",
    );
    executable(
        &root.join("pmset"),
        "#!/bin/sh\n: > \"$HOME/pmset-started\"\nn=0\nwhile [ ! -f \"$HOME/release\" ] && [ $n -lt 300 ]; do /bin/sleep 0.1; n=$((n+1)); done\nprintf 'Assertion status system-wide:\\n   PreventUserIdleDisplaySleep    0\\n'\n",
    );
    fs::write(root.join("idle"), "183000000000").unwrap();
    let _daemon = chat.daemon();
    lab.send("Back during the display report").await;
    chat.closed_long_enough().await;
    let started = root.join("pmset-started");
    timeout(WAIT, async {
        while !started.exists() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    // The person types while pmset still runs.
    fs::write(root.join("idle"), "2000000000").unwrap();
    fs::write(root.join("release"), "").unwrap();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(chat.opened().is_empty());
    assert_eq!(chat.row().unwrap().2, 0);
    // Away again: after ten seconds the next check opens it.
    fs::write(root.join("idle"), "999000000000").unwrap();
    let opened = root.join("opened");
    timeout(Duration::from_secs(20), async {
        while !opened.exists() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(chat.row().unwrap().2, 1);
}

#[tokio::test]
async fn a_failed_open_asks_for_the_chat_and_a_terminal_takeover_forgets_it() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let chat = ClosedChat::new(root).await;
    fs::write(root.join("open-exit"), "1\n").unwrap();
    fs::write(root.join("away"), "").unwrap();
    let _daemon = chat.daemon();
    lab.send("Nobody can open this chat").await;
    chat.closed_long_enough().await;
    let status = timeout(WAIT, async {
        loop {
            let status = value(&mut chat.cmd(&["status", "--json"])).await;
            if status.to_string().contains("could not open this chat") {
                return status;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap();
    assert!(status.to_string().contains("needs_action"), "{status}");
    assert_eq!(chat.row().unwrap().2, 3);
    assert_eq!(chat.opened().len(), 1);
    // The same session continues in a terminal. Its Desktop chat is forgotten.
    let mut terminal = session_cmd(root, "claude", &chat.id, &["internal", "monitor"])
        .spawn()
        .unwrap();
    chat.until(|row| row.is_none()).await;
    terminal.kill().await.unwrap();
    assert_eq!(chat.status().await["route"], "monitor_unverified");
    tokio::time::sleep(Duration::from_millis(1300)).await;
    assert_eq!(chat.opened().len(), 1);
}

fn profile_path(root: &Path) -> std::path::PathBuf {
    fs::read_dir(root.join("state"))
        .unwrap()
        .flatten()
        .find(|f| {
            f.file_name()
                .to_string_lossy()
                .starts_with("claude-background-")
        })
        .unwrap()
        .path()
}

async fn background_on(root: &Path, id: &str) {
    let on = value(&mut session_cmd(root, "claude", id, &["background", "on"])).await;
    assert_eq!(on["background"], "on", "{on}");
}

async fn wait_for_background(root: &Path, id: &str, state: &str) -> Value {
    timeout(WAIT, async {
        loop {
            let status = value(&mut session_cmd(
                root,
                "claude",
                id,
                &["status", "--diagnostic"],
            ))
            .await;
            let info = &status["bindings"][0]["background"];
            if info["state"] == state {
                return info.clone();
            }
            tokio::time::sleep(Duration::from_millis(60)).await;
        }
    })
    .await
    .unwrap()
}

async fn foreground_notice(root: &Path, id: &str, notices: &[Value]) {
    let mut child = session_cmd(root, "claude", id, &["internal", "monitor"])
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    for notice in notices {
        let line = timeout(WAIT, lines.next_line())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let mid = notice["id"].as_str().unwrap();
        assert!(line.contains(mid) || line.contains(&notice_code(root, mid)));
    }
    if let Ok(extra) = timeout(Duration::from_millis(300), lines.next_line()).await {
        panic!("unexpected monitor output after the queued notices: {extra:?}");
    }
}

#[tokio::test]
async fn failed_cli_login_waits_for_the_monitor_and_keeps_later_mail_in_order() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let id = Uuid::new_v4().to_string();
    fs::create_dir(root.join(".claude")).unwrap();
    // Only the monitor has this directory in PATH. The login service does not.
    let bin = root.join("test-bin");
    fs::create_dir_all(&bin).unwrap();
    executable(
        &bin.join("claude"),
        r#"#!/bin/sh
if [ "$1" = agents ]; then echo '[]'; exit 0; fi
echo attempt >> "$HOME/count"
exit 1
"#,
    );
    let chat = |args: &[&str]| session_cmd(root, "claude", &id, args);
    let mut monitor = chat(&["internal", "monitor"]).spawn().unwrap();
    value(&mut chat(&["connect", "--profile", "review"])).await;
    online(root, &id).await;
    background_on(root, &id).await;
    monitor.kill().await.unwrap();
    let mut receiver = daemon(root);
    let first = lab.send("offline").await;
    let info = wait_for_background(root, &id, "needs_monitor").await;
    assert_eq!(info["service_running"], true);
    assert_eq!(info["attempts"], 1);
    // Wait until the first handoff has been durably deferred.
    let second = lab.send("later").await;
    let conn = rusqlite::Connection::open(root.join("state/bindings.db")).unwrap();
    timeout(WAIT, async {
        while conn
            .query_row("SELECT count(*) FROM waiting_notices", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap()
            != 2
        {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    receiver.kill().await.unwrap();
    let _next = daemon(root);
    online(root, &id).await;
    let status = value(&mut chat(&["status", "--diagnostic"])).await;
    assert_eq!(
        status["bindings"][0]["background"]["state"],
        "needs_monitor"
    );
    assert!(!status.to_string().contains(root.to_str().unwrap()));
    foreground_notice(root, &id, &[first, second]).await;
    assert_eq!(fs::read_to_string(root.join("count")).unwrap(), "attempt\n");
    assert_eq!(
        wait_for_background(root, &id, "enabled").await["attempts"],
        1
    );
}

#[tokio::test]
async fn interactive_mcp_initializes_during_a_turn_and_inherited_monitors_exit() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let session = Uuid::new_v4().to_string();
    let mid = Uuid::new_v4().to_string();
    claude_reader(root, &session).await.close().await;
    let path = root.join(format!("state/claude-live-{session}.lock"));
    let exclusive = fs::File::open(&path).unwrap();
    exclusive.try_lock().unwrap();
    let mcp = claude_reader(root, &session).await;
    let monitor = execute(
        session_cmd(root, "claude", &session, &["internal", "monitor"])
            .env("SUPROWIRE_CLAUDE_NOTICE", &mid),
        b"",
    )
    .await;
    assert!(success(monitor).is_empty());
    drop(exclusive);
    timeout(WAIT, async {
        while fs::File::open(&path).unwrap().try_lock().is_ok() {
            tokio::time::sleep(Duration::from_millis(60)).await;
        }
    })
    .await
    .unwrap();
    mcp.close().await;
    fs::File::open(&path).unwrap().try_lock().unwrap();
}

#[tokio::test]
async fn an_open_terminal_is_detected_before_plugin_reload_and_after_monitor_failure() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let id = Uuid::new_v4().to_string();
    fs::create_dir(root.join(".claude")).unwrap();
    fs::write(
        root.join("active"),
        format!(r#"[{{"sessionId":"{id}","kind":"interactive"}}]"#),
    )
    .unwrap();
    executable(
        &root.join("claude"),
        r#"#!/bin/sh
if [ "$1" = agents ] && [ "$2" = --json ]; then
  echo checked >> "$HOME/probe"
  /bin/cat "$HOME/active"
  exit 0
fi
echo unexpected >> "$HOME/count"
"#,
    );
    let mcp = claude_reader(root, &id).await;
    value(
        session_cmd(root, "claude", &id, &["connect", "--profile", "review"])
            .env("CLAUDE_CODE_ENTRYPOINT", "cli"),
    )
    .await;
    background_on(root, &id).await;
    let _d = daemon(root);
    let first = lab.send("still open").await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert!(!root.join("probe").exists());
    drop(mcp);
    let status = wait_for_background(root, &id, "session_active").await;
    assert_eq!(status["attempts"], 0);
    assert!(root.join("probe").exists());
    assert!(!root.join("count").exists());
    foreground_notice(root, &id, &[first]).await;
    assert!(!root.join("count").exists());
}

#[tokio::test]
async fn background_limit_survives_restart_but_never_blocks_the_terminal() {
    let lab = Lab::new().await;
    let root = lab.root.path();
    let id = Uuid::new_v4().to_string();
    fs::create_dir(root.join(".claude")).unwrap();
    executable(
        &root.join("claude"),
        "#!/bin/sh\necho unexpected >> \"$HOME/count\"\n",
    );
    value(
        session_cmd(root, "claude", &id, &["connect", "--profile", "review"])
            .env("CLAUDE_CODE_ENTRYPOINT", "cli"),
    )
    .await;
    background_on(root, &id).await;
    let path = profile_path(root);
    let mut profile: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    profile["attempts"] = json!(vec![time::OffsetDateTime::now_utc().unix_timestamp(); 6]);
    fs::write(path, profile.to_string()).unwrap();
    let _d = daemon(root);
    let msg = lab.send("over limit").await;
    let info = wait_for_background(root, &id, "rate_limited").await;
    assert_eq!(info["attempts"], info["limit"]);
    assert_eq!(info["window_seconds"], 600);
    foreground_notice(root, &id, &[msg]).await;
    assert!(!root.join("count").exists());
}
