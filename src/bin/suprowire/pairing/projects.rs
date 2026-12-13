//! A pairing keeps its original checkout. Only work-chat sending and the
//! sender diagnostic span the other registered worktrees of that repository.
use super::{Connection, Result, path_str, project};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

fn line(path: &Path) -> Option<String> {
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > 8192 {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    (text.lines().count() == 1).then(|| text.trim_end().to_owned())
}

// Paths in bindings were canonical at pairing time. Don't follow a replacement
// symlink, a copied .git file, a submodule pointer, or an arbitrary gitdir.
// Both absolute and relative worktree links must lead back to this checkout.
fn common_dir(root: &Path) -> Option<PathBuf> {
    let file = root.join(".git");
    if file.symlink_metadata().ok()?.is_dir() {
        return (file.join("HEAD").is_file() && file.canonicalize().ok()? == file).then_some(file);
    }
    let link = line(&file)?;
    let dir = root
        .join(link.strip_prefix("gitdir: ")?)
        .canonicalize()
        .ok()?;
    let entries = dir.parent()?;
    let common = entries.parent()?;
    if entries.file_name()? != "worktrees"
        || !common.join("HEAD").is_file()
        || !dir.join("HEAD").is_file()
        || dir
            .join(line(&dir.join("commondir"))?)
            .canonicalize()
            .ok()?
            != common
        || dir.join(line(&dir.join("gitdir"))?).canonicalize().ok()? != file
    {
        return None;
    }
    Some(common.to_owned())
}

// Preserve the device-specific name used by pre-existing private senders.
pub(super) fn main_checkout(root: &Path) -> Option<PathBuf> {
    let common = common_dir(root)?;
    (common.file_name()? == ".git").then_some(common.parent()?.to_owned())
}

#[derive(Default)]
pub(super) struct Scope {
    local: HashSet<String>,
    linked: HashSet<String>,
}

impl Scope {
    pub fn current(conn: &Connection) -> Result<Self> {
        Self::at(conn, &project()?)
    }

    pub fn at(conn: &Connection, root: &Path) -> Result<Self> {
        let mut scope = Self::default();
        let common = common_dir(root);
        let mut matches = HashMap::new();
        // Check only known binding roots. Recompute membership on each call:
        // removing a worktree must revoke access without a database migration.
        // Legacy work_projects entries remain valid for their exact paths only.
        let mut stmt = conn.prepare(
            "SELECT generation,project FROM bindings
             UNION SELECT generation,project FROM sender_projects WHERE project=?",
        )?;
        let mut rows = stmt.query([path_str(root)?])?;
        while let Some(row) = rows.next()? {
            let path = PathBuf::from(row.get::<_, String>(1)?);
            if path == root {
                scope.local.insert(row.get(0)?);
            } else if common.is_some()
                && *matches
                    .entry(path)
                    .or_insert_with_key(|path| common_dir(path) == common)
            {
                scope.linked.insert(row.get(0)?);
            }
        }
        Ok(scope)
    }

    pub fn local(&self, generation: &str) -> bool {
        self.local.contains(generation)
    }

    pub fn contains(&self, generation: &str) -> bool {
        self.local(generation) || self.linked.contains(generation)
    }

    pub fn generations(&self) -> String {
        serde_json::json!(self.local.union(&self.linked).collect::<Vec<_>>()).to_string()
    }
}
