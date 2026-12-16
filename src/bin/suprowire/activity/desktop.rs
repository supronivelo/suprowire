//! Codex Desktop can own a thread in a different process than the CLI
//! daemon. Only consult the local status projection for a *live* writer.
//! Unsupported schemas and inactive threads retain "not loaded".
use super::Signal;
use rusqlite::{Connection, OpenFlags};
use std::{
    collections::HashMap,
    fs::TryLockError,
    fs::{self, Metadata},
    os::unix::fs::MetadataExt,
    path::Path,
    time::Duration,
};

fn owned(path: &Path) -> Option<Metadata> {
    let info = path.symlink_metadata().ok()?;
    (info.is_file() && info.uid() == rustix::process::getuid().as_raw() && info.mode() & 0o022 == 0)
        .then_some(info)
}

fn live(home: &Path, id: &str) -> bool {
    use std::os::unix::fs::OpenOptionsExt;
    if !suprowire::canonical_id(id) {
        return false;
    }
    let path = home.join("thread-writer-locks").join(format!("{id}.lock"));
    if owned(&path).is_none() {
        return false;
    }
    // Never create a lock, wait for a writer, or hold the descriptor during
    // the query. A leftover lock file or a permissions error proves nothing.
    let Ok(file) = fs::OpenOptions::new()
        .read(true)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32)
        .open(path)
    else {
        return false;
    };
    matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock))
}

fn lookup(home: &Path, observations: &mut HashMap<String, Signal>) -> Option<()> {
    let file = home.join("thread_history_1.sqlite");
    owned(&file)?;
    let db = Connection::open_with_flags(
        file,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .ok()?;
    db.busy_timeout(Duration::ZERO).ok()?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")
        .ok()?;
    // Require the per-thread index. Never fall back to scanning history or
    // opening rollouts. No item, error, text or title columns are selected.
    let mut query = db.prepare(
        "SELECT status, completed_at IS NOT NULL FROM thread_turns INDEXED BY idx_thread_turns_page
         WHERE thread_id=? ORDER BY rollout_ordinal DESC LIMIT 1",
    ).ok()?;
    for (id, signal) in observations {
        if *signal != ("unknown", "not_loaded") || !live(home, id) {
            continue;
        }
        if let Ok((status, done)) =
            query.query_row([id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?)))
        {
            *signal = match (status.as_str(), done) {
                ("inProgress", false) => ("working", "unknown"),
                ("completed" | "interrupted", true) => ("idle", "unknown"),
                ("failed", true) => ("problem", "model_error"),
                _ => continue,
            };
        }
    }
    Some(())
}

pub(super) fn supplement(observations: &mut HashMap<String, Signal>) {
    if !observations
        .values()
        .any(|&s| s == ("unknown", "not_loaded"))
    {
        return;
    }
    let Some(home) = crate::codex_check::codex_home() else {
        return;
    };
    lookup(&home, observations);
}

#[test]
fn desktop_requires_an_active_writer_and_cannot_override_direct_metadata() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let id = uuid::Uuid::new_v4().to_string();
    fs::create_dir(home.join("thread-writer-locks")).unwrap();
    let path = home.join(format!("thread-writer-locks/{id}.lock"));
    let file = fs::File::create(path).unwrap();
    file.set_permissions(fs::Permissions::from_mode(0o600))
        .unwrap();
    let path = home.join("thread_history_1.sqlite");
    let db = Connection::open(&path).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
    db.execute_batch(
        "CREATE TABLE thread_turns(thread_id,rollout_ordinal,status,completed_at);
        CREATE UNIQUE INDEX idx_thread_turns_page ON thread_turns(thread_id,rollout_ordinal)",
    )
    .unwrap();
    let unloaded = ("unknown", "not_loaded");
    let read = |prior: Signal| {
        let mut map = HashMap::from([(id.clone(), prior)]);
        lookup(home, &mut map);
        map[&id]
    };
    for (n, (status, done, expected)) in [
        ("completed", Some(10), ("idle", "unknown")),
        ("inProgress", None, ("working", "unknown")),
        ("failed", Some(20), ("problem", "model_error")),
        ("inProgress", Some(30), unloaded),
        ("other", None, unloaded),
    ]
    .into_iter()
    .enumerate()
    {
        db.execute(
            "INSERT INTO thread_turns VALUES (?,?,?,?)",
            rusqlite::params![id, n as i64, status, done],
        )
        .unwrap();
        assert_eq!(read(unloaded), unloaded);
        file.try_lock().unwrap();
        assert_eq!(read(unloaded), expected);
        assert_eq!(read(("waiting", "approval")), ("waiting", "approval"));
        file.unlock().unwrap();
    }
    file.try_lock().unwrap();
    db.execute("DROP INDEX idx_thread_turns_page", []).unwrap();
    assert_eq!(read(unloaded), unloaded);
}
