//! Private volatile state shared by the daemon, plugins and CLI. Presence
//! can fall back to disk. Queue provenance uses a verified tmpfs when available.
//! Never put message content, credentials or encryption keys here.
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
};
use suprowire::{Error, Result, canonical_id, files};

/// Linux desktop processes share a private tmpfs. Scope it to the same
/// installation as the pairing database. Elsewhere use the original private
/// directory with atomic replacement but no journal or fsync.
pub(crate) fn dir(state: &Path) -> PathBuf {
    ram(state).unwrap_or_else(|| state.to_owned())
}

pub(crate) fn ram(state: &Path) -> Option<PathBuf> {
    #[cfg(not(target_os = "linux"))]
    let _ = state;
    #[cfg(target_os = "linux")]
    // TMPFS_MAGIC from linux/magic.h. A runtime directory on persistent
    // storage offers no advantage over the private state directory.
    if let Some(base) = super::configured("XDG_RUNTIME_DIR")
        && base.is_absolute()
        && base
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir() && files::private(&m))
        && rustix::fs::statfs(&base).is_ok_and(|fs| fs.f_type == 0x0102_1994)
    {
        let scope = suprowire::sha256(state.as_os_str().as_encoded_bytes());
        let path = base.join(format!("suprowire-{scope}"));
        if files::mkdir(&path).is_ok()
            && path
                .symlink_metadata()
                .is_ok_and(|m| m.is_dir() && files::private(&m))
        {
            return Some(path);
        }
    }
    None
}

pub(super) fn save(dir: &Path, generation: &str, state: &str) -> Result<()> {
    if !canonical_id(generation) || state.len() > 128 {
        return Err(Error::invalid("receiver state"));
    }
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(state.as_bytes())?;
    tmp.persist(dir.join(format!("receiver-{generation}")))
        .map_err(|e| e.error)?;
    Ok(())
}

/// A persistent disable or disconnect always wins. The caller also checks
/// the process lock before treating any online observation as live.
pub(crate) fn state(dir: &Path, generation: &str, stored: String) -> String {
    if !canonical_id(generation) || matches!(stored.as_str(), "disabled" | "off") {
        return stored;
    }
    let Ok(file) = files::open(&dir.join(format!("receiver-{generation}")), false) else {
        return stored;
    };
    let mut value = String::new();
    if file.take(129).read_to_string(&mut value).is_ok() && !value.is_empty() && value.len() <= 128
    {
        value
    } else {
        stored
    }
}
