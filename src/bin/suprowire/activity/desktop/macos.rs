//! Darwin exposes conflicting flock locks through F_GETLK. Asking whether a
//! read would conflict never takes a lock or interrupts a Desktop writer.
use super::{missing, owned, trusted};
use crate::activity::{Signal, UNKNOWN};
use nix::{
    fcntl::{FcntlArg::F_GETLK, fcntl},
    libc,
};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::ErrorKind,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

fn exclusive(file: &File) -> Option<bool> {
    let mut lock = libc::flock {
        l_type: libc::F_RDLCK,
        l_whence: libc::SEEK_SET as libc::c_short,
        l_start: 0,
        l_len: 0,
        l_pid: 0,
    };
    fcntl(file, F_GETLK(&mut lock)).ok()?;
    classify(&lock)
}

fn classify(lock: &libc::flock) -> Option<bool> {
    match lock.l_type {
        libc::F_UNLCK => Some(false),
        // XNU reports -1 for a file-owned lock. A process-owned POSIX
        // lock or a partial range does not identify a Desktop writer.
        libc::F_WRLCK
            if lock.l_pid == -1
                && lock.l_whence == libc::SEEK_SET as libc::c_short
                && lock.l_start == 0
                && lock.l_len == 0 =>
        {
            Some(true)
        }
        _ => None,
    }
}

fn writer(path: &Path) -> Option<bool> {
    let meta = match path.symlink_metadata() {
        Err(err) if err.kind() == ErrorKind::NotFound => return Some(false),
        result => result.ok()?,
    };
    if !meta.is_file() || !trusted(&meta) || meta.nlink() != 1 {
        return None;
    }
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    let opened = file.metadata().ok()?;
    if !opened.is_file() || !trusted(&opened) || opened.nlink() != 1 {
        return None;
    }
    let active = exclusive(&file)?;
    let named = owned(path)?;
    for item in [&meta, &opened] {
        if item.dev() != named.dev() || item.ino() != named.ino() {
            return None;
        }
    }
    Some(active)
}

pub(super) fn live(
    home: &Path,
    observations: &mut HashMap<String, Signal>,
) -> Option<HashSet<String>> {
    let dir = home.join("thread-writer-locks");
    match fs::symlink_metadata(&dir) {
        Err(err) if err.kind() == ErrorKind::NotFound => return Some(HashSet::new()),
        Ok(meta) if meta.is_dir() && trusted(&meta) => {}
        _ => return None,
    }
    let mut writers = HashSet::new();
    for (id, signal) in observations {
        if !missing(*signal) || !suprowire::canonical_id(id) {
            continue;
        }
        let locked = writer(&dir.join(format!("{id}.lock")));
        if locked == Some(true) {
            writers.insert(id.clone());
        }
        // Neither a possible writer nor an inconclusive probe proves sleep.
        if locked != Some(false) && signal.1 == "not_loaded" {
            *signal = UNKNOWN;
        }
    }
    Some(writers)
}

#[test]
fn only_file_owned_whole_file_conflicts_identify_a_writer() {
    let mut lock = libc::flock {
        l_type: libc::F_WRLCK,
        l_whence: libc::SEEK_SET as _,
        l_start: 0,
        l_len: 0,
        l_pid: -1,
    };
    assert_eq!(classify(&lock), Some(true));
    lock.l_pid = 321;
    assert_eq!(classify(&lock), None);
    lock.l_pid = -1;
    lock.l_len = 8;
    assert_eq!(classify(&lock), None);
    lock.l_len = 0;
    lock.l_start = 1;
    assert_eq!(classify(&lock), None);
    lock.l_type = libc::F_UNLCK;
    assert_eq!(classify(&lock), Some(false));
}

#[test]
fn an_untrusted_path_cannot_claim_a_writer_or_sleep() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("thread-writer-locks");
    fs::create_dir(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    let id = uuid::Uuid::new_v4().to_string();
    let path = dir.join(format!("{id}.lock"));
    let other = dir.join("other.lock");
    let file = File::create(&other).unwrap();
    file.try_lock().unwrap();
    let check = || {
        let mut map = HashMap::from([(id.clone(), ("unknown", "not_loaded"))]);
        assert!(live(root.path(), &mut map).unwrap().is_empty());
        assert_eq!(map[&id], UNKNOWN);
    };
    symlink(&other, &path).unwrap();
    check();
    fs::remove_file(&path).unwrap();
    fs::hard_link(&other, &path).unwrap();
    check();
    fs::remove_file(other).unwrap();
    file.set_permissions(fs::Permissions::from_mode(0o666))
        .unwrap();
    check();
    file.set_permissions(fs::Permissions::from_mode(0o600))
        .unwrap();
    assert_eq!(writer(&path), Some(true));
    file.unlock().unwrap();
    assert_eq!(writer(&path), Some(false));
    file.try_lock().unwrap();
}
