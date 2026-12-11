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
    let info = file.metadata()?;
    #[cfg(unix)]
    let legacy =
        receiver && info.uid() == rustix::process::getuid().as_raw() && info.mode() & 0o022 == 0;
    #[cfg(not(unix))]
    let legacy = receiver;
    if !info.is_file() || !(private(&info) || legacy) {
        return Err(Error::local(
            "unsafe_path",
            "Use a regular file owned by this user with mode 0600.",
        ));
    }
    Ok(file)
}

pub fn publish(file: &tempfile::NamedTempFile, path: &Path) -> io::Result<()> {
    file.as_file().sync_all()?;
    fs::hard_link(file.path(), path)?;
    #[cfg(unix)]
    File::open(parent(path))?.sync_all()?;
    Ok(())
}
