//! Private local state. Publish a complete file exclusively, never by overwriting.
use crate::{Error, Result};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::{
    fs::{self, File, Metadata, OpenOptions},
    io,
    path::Path,
};

pub fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

pub fn mkdir(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    builder.mode(0o700);
    builder.recursive(true).create(path)
}

#[cfg(unix)]
pub fn private(info: &Metadata) -> bool {
    info.uid() == rustix::process::getuid().as_raw() && info.mode() & 0o077 == 0
}

#[cfg(not(unix))]
pub fn private(_: &Metadata) -> bool {
    true
}

pub fn open(path: &Path, write: bool) -> Result<File> {
    open_checked(path, write, false)
}

/// The Python receiver created 0644 state files inside a verified private directory.
/// Permit these there only. Reject any file another user could write.
pub fn receiver_file(path: &Path) -> Result<File> {
    open_checked(path, true, true)
}

fn open_checked(path: &Path, write: bool, receiver: bool) -> Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    if write {
        options.write(true).create(true);
    }
    #[cfg(unix)]
    {
        use rustix::fs::OFlags;
        options
            .mode(0o600)
            .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32);
    }
    if path.is_symlink() {
        return Err(Error::local(
            "unsafe_path",
            "Refusing a symbolic link as a private file.",
        ));
    }
    let file = options.open(path)?;
    check_file(&file.metadata()?, receiver)?;
    Ok(file)
}

fn check_file(info: &Metadata, receiver: bool) -> Result<()> {
    #[cfg(unix)]
    let legacy =
        receiver && info.uid() == rustix::process::getuid().as_raw() && info.mode() & 0o022 == 0;
    #[cfg(not(unix))]
    let legacy = receiver;
    if !info.is_file() || !(private(info) || legacy) {
        return Err(Error::local(
            "unsafe_path",
            "Use a regular file owned by this user with mode 0600.",
        ));
    }
    Ok(())
}

pub enum Database {
    // Pre-Rust receivers used 0644 inside a verified private state directory.
    Receiver,
    Private,
    PrivateReadOnly,
}

/// Only SQLite may open an existing database. On Unix, closing an unrelated
/// descriptor can release the POSIX locks held by every connection in this
/// process. Check metadata without an extra open. On first use, close the
/// temporary file before publishing its name to other threads.
pub fn database(path: &Path, mode: Database) -> Result<rusqlite::Connection> {
    use rusqlite::{Connection, OpenFlags};
    let read_only = matches!(mode, Database::PrivateReadOnly);
    let info = match path.symlink_metadata() {
        Ok(info) => info,
        Err(e) if !read_only && e.kind() == io::ErrorKind::NotFound => {
            let tmp = tempfile::NamedTempFile::new_in(parent(path))?.into_temp_path();
            if let Err(e) = tmp.persist_noclobber(path)
                && e.error.kind() != io::ErrorKind::AlreadyExists
            {
                return Err(e.error.into());
            }
            path.symlink_metadata()?
        }
        Err(e) => return Err(e.into()),
    };
    check_file(&info, matches!(mode, Database::Receiver))?;
    let flags = if read_only {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    } else {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    };
    let conn = Connection::open_with_flags(path, flags | OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
    if !read_only && conn.is_readonly("main")? {
        return Err(io::Error::from(io::ErrorKind::PermissionDenied).into());
    }
    Ok(conn)
}

pub fn publish(file: &tempfile::NamedTempFile, path: &Path) -> io::Result<()> {
    file.as_file().sync_all()?;
    fs::hard_link(file.path(), path)?;
    #[cfg(unix)]
    File::open(parent(path))?.sync_all()?;
    Ok(())
}

#[cfg(all(test, unix))]
#[test]
fn database_preflight_keeps_private_keys_strict_and_rejects_links() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vault.db");
    assert!(database(&path, Database::PrivateReadOnly).is_err());
    assert!(!path.exists());
    drop(database(&path, Database::Private).unwrap());
    assert!(private(&path.metadata().unwrap()));
    drop(database(&path, Database::PrivateReadOnly).unwrap());
    let link = dir.path().join("alias.db");
    symlink(&path, &link).unwrap();
    for mode in [
        Database::Private,
        Database::PrivateReadOnly,
        Database::Receiver,
    ] {
        assert!(database(&link, mode).is_err());
    }
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(database(&path, Database::Private).is_err());
    assert!(database(&path, Database::PrivateReadOnly).is_err());
    drop(database(&path, Database::Receiver).unwrap());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o666)).unwrap();
    assert!(database(&path, Database::Receiver).is_err());
}
