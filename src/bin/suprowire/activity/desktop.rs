//! Codex Desktop can own a thread in a different process than the CLI
//! daemon. Only consult the local status projection for a *live* writer.
//! If the CLI daemon is down, use the same checks as for an unloaded thread.
//! A possible Desktop writer rules out sleep even if its status cannot be read.
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos::live;
#[cfg(target_os = "linux")]
use std::{collections::HashSet, io::Read};

use super::Signal;
use rusqlite::{Connection, OpenFlags};
use std::{
    collections::HashMap, fs::Metadata, os::unix::fs::MetadataExt, path::Path, time::Duration,
};

#[cfg(any(test, target_os = "linux"))]
use std::fs;

fn missing(signal: Signal) -> bool {
    matches!(signal, ("unknown", "not_loaded" | "host_unavailable"))
}

fn trusted(info: &Metadata) -> bool {
    info.uid() == rustix::process::getuid().as_raw() && info.mode() & 0o022 == 0
}

fn owned(path: &Path) -> Option<Metadata> {
    let info = path.symlink_metadata().ok()?;
    (info.is_file() && trusted(&info)).then_some(info)
}

// The same format occurs in /proc/locks and in the lock: lines of fdinfo.
// Reject queued requests ("->"), shared locks and partial byte ranges.
#[cfg(target_os = "linux")]
fn writer(line: &str) -> Option<(u32, u64)> {
    let mut fields = line.split_ascii_whitespace();
    fields.next()?;
    if fields.next()? != "FLOCK" || fields.next()? != "ADVISORY" || fields.next()? != "WRITE" {
        return None;
    }
    let pid = fields.next()?.parse().ok()?;
    let ino = fields.next()?.rsplit_once(':')?.1.parse().ok()?;
    (fields.next()? == "0" && fields.next()? == "EOF" && fields.next().is_none())
        .then_some((pid, ino))
}

// Never take a lock, even briefly: that could prevent Desktop from opening
// a chat. Btrfs reports its superblock device in /proc/locks rather than the
// subvolume device from stat. Use the inode only to shortlist owners, then
// verify device, inode and exclusive lock on the same open descriptor.
#[cfg(target_os = "linux")]
fn live(home: &Path, observations: &mut HashMap<String, Signal>) -> Option<HashSet<String>> {
    let mut wanted = HashMap::new();
    for (id, signal) in observations.iter_mut() {
        if missing(*signal) && suprowire::canonical_id(id) {
            let path = home.join("thread-writer-locks").join(format!("{id}.lock"));
            match path.symlink_metadata() {
                Ok(meta) if meta.is_file() && trusted(&meta) && meta.nlink() == 1 => {
                    wanted.insert((meta.dev(), meta.ino()), id.clone());
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                _ if signal.1 == "not_loaded" => *signal = super::UNKNOWN,
                _ => {}
            }
        }
    }
    if wanted.is_empty() {
        return Some(HashSet::new());
    }
    let mut locks = String::new();
    fs::File::open("/proc/locks")
        .ok()?
        .take(1 << 20)
        .read_to_string(&mut locks)
        .ok()?;
    if locks.len() == 1 << 20 {
        return None;
    }
    // Suppress a false "sleeping" even if fd verification hits the budget,
    // a writer disappears mid-probe or the local schema is unsupported.
    let locked: HashSet<_> = locks
        .lines()
        .filter_map(writer)
        .map(|(_, ino)| ino)
        .collect();
    for ((_, ino), id) in &wanted {
        if locked.contains(ino) && observations[id].1 == "not_loaded" {
            observations.insert(id.clone(), super::UNKNOWN);
        }
    }
    let inodes: HashSet<_> = wanted.keys().map(|&(_, ino)| ino).collect();
    let mut seen = HashSet::new();
    let mut live = HashSet::new();
    let mut budget = 4096;
    for (pid, ino) in locks.lines().filter_map(writer) {
        if !inodes.contains(&ino) || !seen.insert(pid) {
            continue;
        }
        let proc = Path::new("/proc").join(pid.to_string());
        if !proc
            .metadata()
            .is_ok_and(|m| m.uid() == rustix::process::getuid().as_raw())
        {
            continue;
        }
        let Ok(entries) = proc.join("fd").read_dir() else {
            continue;
        };
        for entry in entries.flatten() {
            if budget == 0 || live.len() == wanted.len() {
                return Some(live);
            }
            budget -= 1;
            let Ok(meta) = fs::metadata(entry.path()) else {
                continue;
            };
            let Some(id) = wanted.get(&(meta.dev(), meta.ino())) else {
                continue;
            };
            let info = proc.join("fdinfo").join(entry.file_name());
            if fs::read_to_string(info).is_ok_and(|s| {
                s.lines().any(|line| {
                    line.strip_prefix("lock:").and_then(writer) == Some((pid, meta.ino()))
                })
            }) {
                live.insert(id.clone());
            }
        }
    }
    Some(live)
}

fn lookup(home: &Path, observations: &mut HashMap<String, Signal>) -> Option<()> {
    let writers = live(home, observations)?;
    // The CLI daemon cannot see every Desktop thread. Only this probe can
    // confirm sleep. A skipped or failed probe leaves not_loaded unknown.
    // live() clears not_loaded for every possible or unverified writer.
    for (id, signal) in observations.iter_mut() {
        if *signal == ("unknown", "not_loaded")
            && suprowire::canonical_id(id)
            && !writers.contains(id)
        {
            *signal = ("sleeping", "not_loaded");
        }
    }
    if writers.is_empty() {
        return None;
    }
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
        if !writers.contains(id) {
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
    if !observations.values().copied().any(missing) {
        return;
    }
    let Some(home) = crate::codex_check::codex_home() else {
        return;
    };
    lookup(&home, observations);
}

#[test]
#[cfg(target_os = "linux")]
fn desktop_requires_a_granted_whole_file_writer() {
    assert_eq!(
        writer("1: FLOCK ADVISORY WRITE 31 00:af:456 0 EOF"),
        Some((31, 456))
    );
    for row in [
        "1: -> FLOCK ADVISORY WRITE 31 00:af:456 0 EOF",
        "2: FLOCK ADVISORY READ 31 00:af:456 0 EOF",
        "3: POSIX ADVISORY WRITE 31 00:af:456 0 EOF",
        "4: FLOCK ADVISORY WRITE 31 00:af:456 1 EOF",
        "5: FLOCK ADVISORY WRITE 31 00:af:456 0 42",
    ] {
        assert_eq!(writer(row), None);
    }
}

#[test]
fn desktop_requires_an_active_writer_and_cannot_override_direct_metadata() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let id = uuid::Uuid::new_v4().to_string();
    let dir = home.join("thread-writer-locks");
    fs::create_dir(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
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
    let sleeping = ("sleeping", "not_loaded");
    let offline = ("unknown", "host_unavailable");
    let read = |prior: Signal| {
        let mut map = HashMap::from([(id.clone(), prior)]);
        lookup(home, &mut map);
        map[&id]
    };
    for (n, (status, done, expected)) in [
        ("completed", Some(10), ("idle", "unknown")),
        ("inProgress", None, ("working", "unknown")),
        ("failed", Some(20), ("problem", "model_error")),
        ("inProgress", Some(30), super::UNKNOWN),
        ("other", None, super::UNKNOWN),
    ]
    .into_iter()
    .enumerate()
    {
        db.execute(
            "INSERT INTO thread_turns VALUES (?,?,?,?)",
            rusqlite::params![id, n as i64, status, done],
        )
        .unwrap();
        assert_eq!(read(unloaded), sleeping);
        assert_eq!(read(offline), offline);
        file.try_lock_shared().unwrap();
        assert_eq!(read(unloaded), sleeping);
        file.unlock().unwrap();
        file.try_lock().unwrap();
        assert_eq!(read(unloaded), expected);
        assert_eq!(
            read(offline),
            if expected == super::UNKNOWN {
                offline
            } else {
                expected
            }
        );
        for prior in [
            ("waiting", "approval"),
            ("unknown", "unknown"),
            ("problem", "thread_unavailable"),
        ] {
            assert_eq!(read(prior), prior);
        }
        file.unlock().unwrap();
    }
    file.try_lock().unwrap();
    db.execute("DROP INDEX idx_thread_turns_page", []).unwrap();
    assert_eq!(read(unloaded), super::UNKNOWN);
    assert_eq!(read(offline), offline);
    file.unlock().unwrap();
    assert_eq!(read(unloaded), sleeping);
}

#[test]
fn desktop_proof_is_specific_to_each_thread() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("thread-writer-locks");
    fs::create_dir(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    let [absent, broken, first, second] = std::array::from_fn(|_| uuid::Uuid::new_v4().to_string());
    let path = |id: &str| dir.join(format!("{id}.lock"));
    symlink(path(&absent), path(&broken)).unwrap();
    let file = fs::File::create(path(&first)).unwrap();
    file.try_lock().unwrap();
    fs::hard_link(path(&first), path(&second)).unwrap();
    let mut map = [&absent, &broken, &first, &second]
        .into_iter()
        .map(|id| (id.clone(), ("unknown", "not_loaded")))
        .collect();
    lookup(temp.path(), &mut map);
    assert_eq!(map[&absent], ("sleeping", "not_loaded"));
    for id in [&broken, &first, &second] {
        assert_eq!(map[id], super::UNKNOWN);
    }
}
