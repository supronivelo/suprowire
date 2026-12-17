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

    // A standalone desktop picker has no project of its own. Only use a
    // path obtained from a verified main pairing in the local database.
    pub fn selected(conn: &Connection, root: Option<&Path>) -> Result<Self> {
        match root {
            Some(root) => Self::at(conn, root),
            None => Self::current(conn),
        }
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
        // Resolving a worktree can touch slow or unavailable mounts.
        // Release the statement's read lock before any filesystem probes.
        let rows = stmt
            .query_map([path_str(root)?], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    PathBuf::from(row.get::<_, String>(1)?),
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (generation, path) in rows {
            if path == root {
                scope.local.insert(generation);
            } else if common.is_some()
                && *matches
                    .entry(path)
                    .or_insert_with_key(|path| common_dir(path) == common)
            {
                scope.linked.insert(generation);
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn worktrees_can_share_a_bare_or_submodule_git_dir_without_inheriting_the_parent() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let parent = root.join(".git");
        fs::create_dir(&parent).unwrap();
        fs::write(parent.join("HEAD"), "ref: refs/heads/main").unwrap();
        for common in [root.join("bare.git"), parent.join("modules/lib")] {
            fs::create_dir_all(&common).unwrap();
            fs::write(common.join("HEAD"), "ref: refs/heads/main").unwrap();
            for name in ["first", "second"] {
                let path = root.join(name);
                let admin = common.join("worktrees").join(name);
                fs::create_dir_all(&path).unwrap();
                fs::create_dir_all(&admin).unwrap();
                let gitfile = path.join(".git");
                fs::write(&gitfile, format!("gitdir: {}\n", admin.display())).unwrap();
                fs::write(admin.join("gitdir"), gitfile.to_str().unwrap()).unwrap();
                fs::write(admin.join("commondir"), "../..").unwrap();
                fs::write(admin.join("HEAD"), "ref: refs/heads/main").unwrap();
                assert_eq!(common_dir(&path).as_ref(), Some(&common));
                assert_ne!(common_dir(&path), common_dir(&root));
            }
            // A plain pointer to that same directory has no reciprocal record.
            let other = root.join("other");
            fs::create_dir_all(&other).unwrap();
            fs::write(
                other.join(".git"),
                format!("gitdir: {}\n", common.display()),
            )
            .unwrap();
            assert_eq!(common_dir(&other), None);
        }
    }
}
