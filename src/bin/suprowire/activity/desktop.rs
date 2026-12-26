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

// The kernel produces /proc/locks in page-sized reads and resumes each read
// by position. A lock released elsewhere in between, for example by SQLite,
// shifts the list and skips a line. Merge several passes, so a held writer
// lock is missed only if every pass skips it.
#[cfg(target_os = "linux")]
fn whole_file_writers() -> Option<HashSet<(u32, u64)>> {
    let mut found = HashSet::new();
    for _ in 0..3 {
        let mut locks = String::new();
        fs::File::open("/proc/locks")
            .ok()?
            .take(1 << 20)
            .read_to_string(&mut locks)
            .ok()?;
        if locks.len() == 1 << 20 {
            return None;
        }
        found.extend(locks.lines().filter_map(writer));
    }
    Some(found)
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
    let candidates = whole_file_writers()?;
    // Suppress a false "sleeping" even if fd verification hits the budget,
    // a writer disappears mid-probe or the local schema is unsupported.
    let locked: HashSet<_> = candidates.iter().map(|&(_, ino)| ino).collect();
    for ((_, ino), id) in &wanted {
        if locked.contains(ino) && observations[id].1 == "not_loaded" {
            observations.insert(id.clone(), super::UNKNOWN);
        }
    }
    let inodes: HashSet<_> = wanted.keys().map(|&(_, ino)| ino).collect();
    let mut seen = HashSet::new();
    let mut live = HashSet::new();
    let mut budget = 4096;
    for &(pid, ino) in &candidates {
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

fn open(file: &Path) -> Option<Connection> {
    owned(file)?;
    let db = Connection::open_with_flags(
        file,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .ok()?;
    db.busy_timeout(Duration::ZERO).ok()?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")
        .ok()?;
    Some(db)
}

// Desktop names the rollout of a thread rollout-<time>-<thread>.jsonl and
// that of a branched chat rollout-<time>-<thread>_<branch>.jsonl, either
// optionally compressed as .jsonl.zst. History of the current branch is
// projected under the branch ID. Accept only the thread's own name, an
// exact YYYY-MM-DDTHH-MM-SS time and at most one canonical branch; anything
// else is ambiguous and gives no key.
fn history_key<'a>(id: &'a str, path: &'a str) -> Option<&'a str> {
    let name = Path::new(path)
        .file_name()?
        .to_str()?
        .strip_prefix("rollout-")?;
    let name = name.strip_suffix(".zst").unwrap_or(name);
    let name = name.strip_suffix(".jsonl")?;
    let (stem, branch) = match name.split_once('_') {
        Some((stem, branch)) => (stem, Some(branch)),
        None => (name, None),
    };
    let time = stem.strip_suffix(id)?.strip_suffix('-')?;
    let shape = time.len() == 19
        && time.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 | 13 | 16 => b == b'-',
            10 => b == b'T',
            _ => b.is_ascii_digit(),
        });
    if !shape {
        return None;
    }
    // Like Codex, require a real calendar date and time of day.
    let n = |at: usize, len: usize| time[at..at + len].parse::<u16>().ok();
    let month = time::Month::try_from(u8::try_from(n(5, 2)?).ok()?).ok()?;
    time::Date::from_calendar_date(n(0, 4)?.into(), month, u8::try_from(n(8, 2)?).ok()?).ok()?;
    time::Time::from_hms(
        u8::try_from(n(11, 2)?).ok()?,
        u8::try_from(n(14, 2)?).ok()?,
        u8::try_from(n(17, 2)?).ok()?,
    )
    .ok()?;
    match branch {
        None => Some(id),
        Some(branch) if branch != id && suprowire::canonical_id(branch) => Some(branch),
        Some(_) => None,
    }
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
    let state = open(&home.join("state_5.sqlite"))?;
    // A primary key lookup. Only the rollout path is selected, never a title,
    // preview or message, and the rollout file itself is never opened.
    let mut rollout = state
        .prepare("SELECT rollout_path FROM threads WHERE id=?")
        .ok()?;
    let db = open(&home.join("thread_history_1.sqlite"))?;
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
        // A branched chat keeps the turns of its earlier branch under the
        // thread ID. Without a verified key for the current branch the
        // thread stays unknown rather than reporting a stale state.
        let Ok(path) = rollout.query_row([id], |r| r.get::<_, String>(0)) else {
            continue;
        };
        let Some(key) = history_key(id, &path) else {
            continue;
        };
        if let Ok((status, done)) = query.query_row([key], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?))
        }) {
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

/// A failed probe proves neither that the thread is free nor that an app
/// has claimed it. Never take even a temporary lock to find out.
pub(super) fn writer_held(home: &Path, session: &str) -> Option<bool> {
    if !suprowire::canonical_id(session) {
        return None;
    }
    let unloaded = ("unknown", "not_loaded");
    let mut observations = HashMap::from([(session.to_owned(), unloaded)]);
    if live(home, &mut observations)?.contains(session) {
        return Some(true);
    }
    (observations[session] == unloaded).then_some(false)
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
    rollouts(
        home,
        &[(&id, &format!("rollout-2026-12-18T14-03-07-{id}.jsonl"))],
    );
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

#[cfg(test)]
fn rollouts(home: &Path, threads: &[(&str, &str)]) -> Connection {
    use std::os::unix::fs::PermissionsExt;
    let path = home.join("state_5.sqlite");
    let db = Connection::open(&path).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS threads(id TEXT PRIMARY KEY, rollout_path TEXT NOT NULL, title TEXT)",
    )
    .unwrap();
    for (id, name) in threads {
        db.execute(
            "INSERT INTO threads VALUES (?,?,'title')",
            [
                id,
                &format!("/home/u/.codex/sessions/2026/12/18/{name}").as_str(),
            ],
        )
        .unwrap();
    }
    db
}

#[test]
fn the_history_key_follows_only_a_verified_branch_of_the_same_thread() {
    let id = "019b2f6e-1111-7000-8000-000000000001";
    let branch = "019b2f6e-2222-7000-8000-000000000002";
    const OTHER: &str = "019b2f6e-3333-7000-8000-000000000003";
    let dir = "/Users/u/.codex/sessions/2026/12/18";
    let key = |name: &str| history_key(id, &format!("{dir}/{name}")).map(str::to_owned);
    assert_eq!(
        key(&format!("rollout-2026-12-18T14-03-07-{id}.jsonl")),
        Some(id.into())
    );
    assert_eq!(
        key(&format!("rollout-2026-12-18T14-03-07-{id}_{branch}.jsonl")),
        Some(branch.into())
    );
    assert_eq!(
        key(&format!("rollout-2024-02-29T23-59-59-{id}.jsonl")),
        Some(id.into())
    );
    assert_eq!(
        key(&format!("rollout-2026-12-18T14-03-07-{id}.jsonl.zst")),
        Some(id.into())
    );
    assert_eq!(
        key(&format!(
            "rollout-2026-12-18T14-03-07-{id}_{branch}.jsonl.zst"
        )),
        Some(branch.into())
    );
    for name in [
        // Another thread's rollout, or none at all.
        format!("rollout-2026-12-18T14-03-07-{branch}.jsonl"),
        format!("rollout-2026-12-18T14-03-07-{branch}_{id}.jsonl"),
        format!("{id}_{branch}.jsonl"),
        format!("rollout-2026-12-18T14-03-07-{id}_{branch}.json"),
        format!("rollout-2026-12-18T14-03-07-x{id}_{branch}.jsonl"),
        // The last UUID alone is not enough, nor a repeated thread ID.
        format!("rollout-2026-12-18T14-03-07-{OTHER}_{branch}.jsonl"),
        format!("rollout-2026-12-18T14-03-07-{id}-{id}_{branch}.jsonl"),
        format!("rollout-{id}_{branch}.jsonl"),
        format!("rollout-2026-12-18-{id}_{branch}.jsonl"),
        format!("rollout-2026-12-18T14:03:07-{id}_{branch}.jsonl"),
        // The right shape, but not a real date or time of day.
        format!("rollout-2026-02-30T14-03-07-{id}.jsonl"),
        format!("rollout-2026-13-18T14-03-07-{id}.jsonl"),
        format!("rollout-2026-00-18T14-03-07-{id}.jsonl"),
        format!("rollout-2026-12-18T25-61-00-{id}.jsonl"),
        format!("rollout-2026-12-18T14-03-60-{id}.jsonl"),
        format!("rollout--{id}.jsonl"),
        format!("rollout-2026-12-18T14-03-07-{OTHER}-{id}.jsonl"),
        // At most one compression suffix, and only after .jsonl.
        format!("rollout-2026-12-18T14-03-07-{id}.jsonl.zst.zst"),
        format!("rollout-2026-12-18T14-03-07-{id}.zst.jsonl"),
        format!("rollout-2026-12-18T14-03-07-{id}.zst"),
        // A branch that is not one canonical ID.
        format!("rollout-2026-12-18T14-03-07-{id}_{id}.jsonl"),
        format!("rollout-2026-12-18T14-03-07-{id}_.jsonl"),
        format!("rollout-2026-12-18T14-03-07-{id}_{branch}_{branch}.jsonl"),
        format!("rollout-2026-12-18T14-03-07-{id}__{branch}.jsonl"),
        format!(
            "rollout-2026-12-18T14-03-07-{id}_{}.jsonl",
            branch.to_uppercase()
        ),
        format!(
            "rollout-2026-12-18T14-03-07-{id}_{}.jsonl",
            branch.replace('-', "")
        ),
    ] {
        assert_eq!(key(&name), None, "{name}");
    }
    assert_eq!(history_key(id, ""), None);
    assert_eq!(history_key(id, &format!("{dir}/")), None);
}

// Desktop locks the thread, so the CLI daemon reports notLoaded. The thread
// ID ends with a failed turn of an abandoned branch while the current branch
// is projected under its own ID.
#[test]
fn a_branched_desktop_chat_reports_its_current_branch() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let dir = home.join("thread-writer-locks");
    fs::create_dir(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    let [branched, branch, plain, unmapped, ambiguous] =
        std::array::from_fn(|_| uuid::Uuid::new_v4().to_string());
    let locks: Vec<_> = [&branched, &plain, &unmapped, &ambiguous]
        .into_iter()
        .map(|id| {
            let file = fs::File::create(dir.join(format!("{id}.lock"))).unwrap();
            file.set_permissions(fs::Permissions::from_mode(0o600))
                .unwrap();
            file.try_lock().unwrap();
            file
        })
        .collect();
    let time = "rollout-2026-12-18T14-03-07";
    let state = rollouts(
        home,
        &[
            (&branched, &format!("{time}-{branched}_{branch}.jsonl")),
            (&plain, &format!("{time}-{plain}.jsonl")),
            (
                &ambiguous,
                &format!("{time}-{ambiguous}_{branch}_{plain}.jsonl"),
            ),
        ],
    );
    let path = home.join("thread_history_1.sqlite");
    let db = Connection::open(&path).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
    db.execute_batch(
        "CREATE TABLE thread_turns(thread_id,rollout_ordinal,status,completed_at);
        CREATE UNIQUE INDEX idx_thread_turns_page ON thread_turns(thread_id,rollout_ordinal)",
    )
    .unwrap();
    let turn = |id: &str, n: i64, status: &str, done: Option<i64>| {
        db.execute(
            "INSERT INTO thread_turns VALUES (?,?,?,?)",
            rusqlite::params![id, n, status, done],
        )
        .unwrap();
    };
    // The abandoned branch failed with modelNotFound; every original key
    // ends there. Only the plain chat really failed.
    for id in [&branched, &unmapped, &ambiguous] {
        turn(id, 0, "completed", Some(1));
        turn(id, 1, "failed", Some(2));
    }
    turn(&plain, 0, "failed", Some(2));
    turn(&branch, 0, "completed", Some(3));
    turn(&branch, 1, "completed", Some(4));
    let read = || {
        let mut map: HashMap<_, _> = [&branched, &plain, &unmapped, &ambiguous]
            .into_iter()
            .map(|id| (id.clone(), ("unknown", "not_loaded")))
            .collect();
        lookup(home, &mut map);
        map
    };
    let map = read();
    assert_eq!(map[&branched], ("idle", "unknown"));
    assert_eq!(map[&plain], ("problem", "model_error"));
    assert_eq!(map[&unmapped], super::UNKNOWN);
    assert_eq!(map[&ambiguous], super::UNKNOWN);
    turn(&branch, 2, "inProgress", None);
    assert_eq!(read()[&branched], ("working", "unknown"));
    db.execute(
        "UPDATE thread_turns SET status='completed', completed_at=5 WHERE thread_id=? AND rollout_ordinal=2",
        [&branch],
    )
    .unwrap();
    assert_eq!(read()[&branched], ("idle", "unknown"));
    turn(&branch, 3, "failed", Some(6));
    assert_eq!(read()[&branched], ("problem", "model_error"));
    // A branch without projected turns yet is not the old branch's failure.
    state
        .execute(
            "UPDATE threads SET rollout_path=? WHERE id=?",
            [&format!("/x/{time}-{branched}_{unmapped}.jsonl"), &branched],
        )
        .unwrap();
    db.execute("DELETE FROM thread_turns WHERE thread_id=?", [&unmapped])
        .unwrap();
    assert_eq!(read()[&branched], super::UNKNOWN);
    // A locked or missing mapping database classifies no writer. A thread
    // without a writer still sleeps and a direct status is kept.
    state
        .execute(
            "UPDATE threads SET rollout_path=? WHERE id=?",
            [&format!("/x/{time}-{branched}_{branch}.jsonl"), &branched],
        )
        .unwrap();
    let failed = ("problem", "model_error");
    assert_eq!(read()[&branched], failed);
    let asleep = uuid::Uuid::new_v4().to_string();
    let check = || {
        let mut map: HashMap<_, _> = [&branched, &plain, &unmapped, &ambiguous, &asleep]
            .into_iter()
            .map(|id| (id.clone(), ("unknown", "not_loaded")))
            .collect();
        map.insert(plain.clone(), ("waiting", "approval"));
        lookup(home, &mut map);
        assert_eq!(map[&plain], ("waiting", "approval"));
        assert_eq!(map[&asleep], ("sleeping", "not_loaded"));
        for id in [&branched, &unmapped, &ambiguous] {
            assert_eq!(map[id], super::UNKNOWN);
        }
    };
    state.execute_batch("BEGIN EXCLUSIVE").unwrap();
    check();
    state.execute_batch("ROLLBACK").unwrap();
    assert_eq!(read()[&branched], failed);
    drop(state);
    fs::remove_file(home.join("state_5.sqlite")).unwrap();
    check();
    drop(locks);
}
