//! Decide whether a background resume is appropriate for this exact thread.
//! Codex records the originator at creation; a live writer always takes
//! precedence over that historical metadata.
use rusqlite::{Connection, OpenFlags};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

fn terminal(source: &str, originator: Option<&str>) -> bool {
    match originator {
        Some("codex-tui") => true,
        None | Some("" | "codex_cli_rs") => source == "cli",
        _ => false,
    }
}

fn terminal_thread(home: &Path, session: &str) -> Option<bool> {
    if !suprowire::canonical_id(session) {
        return None;
    }
    let path = home.join("state_5.sqlite");
    let info = path.symlink_metadata().ok()?;
    if !info.is_file() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if info.uid() != rustix::process::getuid().as_raw() || info.mode() & 0o022 != 0 {
            return None;
        }
    }
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .ok()?;
    conn.busy_timeout(Duration::ZERO).ok()?;
    conn.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")
        .ok()?;
    // Older state databases have a source but no originator column. Only
    // fall back when the schema confirms that the column is absent. A
    // failed read of present metadata is not evidence of terminal origin.
    let has_originator: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('threads') WHERE name='originator')",
            [],
            |r| r.get(0),
        )
        .ok()?;
    let sql = if has_originator {
        "SELECT source,originator FROM threads WHERE id=?"
    } else {
        "SELECT source,NULL FROM threads WHERE id=?"
    };
    conn.query_row(sql, [session], |r| {
        let source: String = r.get(0)?;
        let originator: Option<String> = r.get(1)?;
        Ok(terminal(&source, originator.as_deref()))
    })
    .ok()
}

fn preference_path(session: &str) -> Option<PathBuf> {
    // This preference belongs to the Codex thread, including across a
    // disconnect and a new pairing of the same thread.
    suprowire::canonical_id(session)
        .then(|| crate::receiver::state_dir(None).ok())
        .flatten()
        .map(|dir| dir.join(format!("codex-primary-{session}")))
}

fn read_preference(path: &Path) -> Option<bool> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        _ => {}
    }
    // A malformed or inaccessible preference is not evidence that SuproWire
    // may start a terminal. Store no chat content, paths or model metadata.
    let mut recorded = String::new();
    Some(suprowire::files::open(path, false).is_ok_and(|file| {
        file.take(16).read_to_string(&mut recorded).is_ok() && recorded == "terminal"
    }))
}

/// Desktop supplies this originator to its own local MCP and shell processes.
/// Remember a verified Desktop observation even if the thread was created in
/// the CLI. A headless daemon's tool calls cannot reset that preference.
pub(crate) fn observe_frontend(session: &str, pairing: bool) {
    let terminal = match std::env::var("CODEX_INTERNAL_ORIGINATOR_OVERRIDE").as_deref() {
        Ok("Codex Desktop") => false,
        Ok("codex-tui") if pairing => true,
        Err(_)
            if pairing
                && super::codex_home()
                    .is_some_and(|home| terminal_thread(&home, session) == Some(true))
                && std::env::var_os("CODEX_APP_RUNTIME_CLI_PATH").is_none() =>
        {
            true
        }
        _ => return,
    };
    let Some(path) = preference_path(session) else {
        return;
    };
    if read_preference(&path) == Some(terminal) {
        return;
    }
    let _ = (|| -> std::io::Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(suprowire::files::parent(&path))?;
        file.write_all(if terminal { b"terminal" } else { b"desktop" })?;
        file.persist(path).map_err(|e| e.error)?;
        Ok(())
    })();
}

pub(crate) fn may_resume(session: &str) -> bool {
    let Some(home) = super::codex_home() else {
        return false;
    };
    preference_path(session)
        .and_then(|path| read_preference(&path))
        .or_else(|| terminal_thread(&home, session))
        == Some(true)
        && crate::activity::codex_writer_free(&home, session)
}

#[test]
fn only_terminal_origin_allows_background_resume() {
    let home = tempfile::tempdir().unwrap();
    let db = Connection::open(home.path().join("state_5.sqlite")).unwrap();
    db.execute_batch("CREATE TABLE threads(id TEXT PRIMARY KEY, source TEXT, originator TEXT)")
        .unwrap();
    for (source, origin, expected) in [
        ("vscode", Some("Codex Desktop"), false),
        ("cli", Some("Codex Desktop"), false),
        ("vscode", Some("codex-tui"), true),
        ("cli", None, true),
        ("vscode", None, false),
        ("cli", Some("other-client"), false),
    ] {
        let id = uuid::Uuid::new_v4().to_string();
        db.execute(
            "INSERT INTO threads VALUES (?,?,?)",
            rusqlite::params![id, source, origin],
        )
        .unwrap();
        assert_eq!(terminal_thread(home.path(), &id), Some(expected));
    }
    assert_eq!(
        terminal_thread(home.path(), &uuid::Uuid::new_v4().to_string()),
        None
    );
    assert_eq!(terminal_thread(home.path(), "../other"), None);
}

#[test]
fn legacy_state_without_originator_requires_terminal_source() {
    let home = tempfile::tempdir().unwrap();
    let db = Connection::open(home.path().join("state_5.sqlite")).unwrap();
    db.execute_batch("CREATE TABLE threads(id TEXT PRIMARY KEY, source TEXT)")
        .unwrap();
    for (source, expected) in [("cli", true), ("vscode", false), ("unknown", false)] {
        let id = uuid::Uuid::new_v4().to_string();
        db.execute(
            "INSERT INTO threads VALUES (?,?)",
            rusqlite::params![id, source],
        )
        .unwrap();
        assert_eq!(terminal_thread(home.path(), &id), Some(expected));
    }
}

#[test]
fn invalid_or_foreign_preferences_do_not_authorize_terminal_resume() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("frontend");
    assert_eq!(read_preference(&path), None);
    let mut file = suprowire::files::open(&path, true).unwrap();
    file.write_all(b"terminal").unwrap();
    drop(file);
    assert_eq!(read_preference(&path), Some(true));
    std::fs::write(&path, "terminal with trailing data").unwrap();
    assert_eq!(read_preference(&path), Some(false));
    std::fs::write(&path, "desktop").unwrap();
    assert_eq!(read_preference(&path), Some(false));
    #[cfg(unix)]
    {
        use std::os::unix::fs::{PermissionsExt, symlink};
        std::fs::write(&path, "terminal").unwrap();
        let link = home.path().join("link");
        symlink(&path, &link).unwrap();
        assert_eq!(read_preference(&link), Some(false));
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o666)).unwrap();
        assert_eq!(read_preference(&path), Some(false));
    }
}
