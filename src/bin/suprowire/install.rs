//! Install the two optional integrations in the current user's home.
//! Keep credential files, model settings and other MCP servers out of the installation.
use crate::pairing::Host;
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use suprowire::{Error, Result, files};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
    time::timeout,
};

fn publish(path: &Path, write: impl FnOnce(&mut fs::File) -> io::Result<()>) -> Result<()> {
    let dir = files::parent(path);
    files::mkdir(dir)?;
    if path.is_symlink() || (path.try_exists()? && !path.is_file()) {
        return Err(Error::local(
            "unsafe_path",
            "Refusing to overwrite a link or non-file during installation.",
        ));
    }
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    write(tmp.as_file_mut())?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}
pub(crate) fn text(path: &Path, body: &str) -> Result<()> {
    publish(path, |f| f.write_all(body.as_bytes()))
}
fn settings(home: &Path, var: &str, default: &str) -> PathBuf {
    env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(default))
}
// A release binary carries both marketplace catalogs and all plugin resources.
// Keep profiles, session IDs and machine-specific settings out of these files.
macro_rules! assets {
    ($root:expr, $source:literal, $($path:literal),+ $(,)?) => {{
        let dir = $root;
        if dir.is_symlink() {
            return Err(Error::local("unsafe_path", "The integration folder is a symlink."));
        }
        $(publish(&dir.join($path), |file| file.write_all(
            include_bytes!(concat!("../../../integrations/", $source, $path))
        ))?;)+
    }}
}

fn codex_skill(dir: &Path) -> Result<()> {
    assets!(
        dir,
        "codex/suprowire/skills/chat/",
        "SKILL.md",
        "agents/openai.yaml"
    );
    Ok(())
}

fn claude_plugin(dir: &Path) -> Result<()> {
    assets!(
        dir,
        "claude/suprowire/",
        ".claude-plugin/plugin.json",
        ".claude-plugin/icon.png",
        "README.md",
        ".mcp.json",
        "monitors/monitors.json",
        "hooks/hooks.json",
        "hooks/desktop.js",
        "hooks/receipts.js",
        "hooks/state.d.ts",
        "skills/connect/SKILL.md",
        "skills/status/SKILL.md",
        "skills/workspace/SKILL.md",
        "skills/disconnect/SKILL.md",
    );
    // Retire the skills 3.0 merged into workspace and connect. Keep local
    // edits and never follow a link outside the managed catalog.
    let skills = dir.join("skills");
    if !skills.is_symlink() {
        for name in [
            "namespace",
            "delete-address",
            "delete-namespace",
            "delete-workspace",
        ] {
            let folder = skills.join(name);
            let old = folder.join("SKILL.md");
            let backup = folder.join("SKILL.md.retired");
            if !folder.is_symlink()
                && !old.is_symlink()
                && old.is_file()
                && !backup.is_symlink()
                && !backup.try_exists()?
            {
                fs::rename(old, backup)?;
            }
        }
    }
    Ok(())
}

fn marketplace(home: &Path) -> PathBuf {
    settings(home, "XDG_DATA_HOME", ".local/share").join("suprowire/marketplace")
}

const PLUGIN: &str = "suprowire@supro-nivelo";

async fn plugin_command(
    home: &Path,
    host: Host,
    program: &Path,
    args: &[&std::ffi::OsStr],
) -> Result<()> {
    let result = timeout(
        Duration::from_secs(60),
        Command::new(program)
            .arg("plugin")
            .args(args)
            .current_dir(home)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .status(),
    )
    .await;
    if matches!(result, Ok(Ok(status)) if status.success()) {
        return Ok(());
    }
    Err(Error::local(
        "plugin_install",
        format!(
            "Could not run {} plugin {}. Check the client CLI on PATH and its local marketplace settings.",
            host.key(),
            args[0].to_string_lossy()
        ),
    ))
}

// Desktop hosts sometimes expose their CLI only during the initial setup.
// Remember that path outside the catalog. Ignore relative PATH entries.
fn manager(host: Host, saved: &Path, refresh: bool) -> Result<PathBuf> {
    if refresh && saved.try_exists()? {
        let path = PathBuf::from(fs::read_to_string(saved)?);
        if path.is_absolute() && path.is_file() {
            return Ok(path);
        }
    }
    env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(host.key()))
        .find(|p| p.is_file())
        .ok_or_else(|| {
            Error::local(
                "plugin_install",
                format!("Cannot find the {} CLI.", host.key()),
            )
        })
}

pub fn claude_program() -> Result<PathBuf> {
    let saved = crate::receiver::state_dir(None)?.join("claude-manager");
    manager(Host::Claude, &saved, true)
}

// An installation with both clients shares one login service. Do not
// restart the Codex receiver or replace its PATH when adding Claude.
pub async fn ensure_claude_service(home: &Path) -> Result<()> {
    let dir = crate::receiver::state_dir(None)?;
    let _setup = crate::receiver::lock(&dir.join("service-setup.lock"))?;
    let warning = dir.join(SERVICE_WARNING);
    if crate::receiver::lock(&dir.join("daemon.lock")).is_ok()
        && let Err(e) = service(home).await
    {
        // An automatic update runs this where nobody sees its output.
        let _ = text(&warning, &e.message);
        return Err(e);
    }
    match fs::remove_file(&warning) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

const SERVICE_WARNING: &str = "service-warning";

/// The running service supersedes an earlier failure to start it.
pub fn clear_service_warning() {
    if let Ok(dir) = crate::receiver::state_dir(None) {
        let _ = fs::remove_file(dir.join(SERVICE_WARNING));
    }
}

/// Why the background service last failed to start, until it starts.
pub fn service_warning() -> Option<String> {
    let path = crate::receiver::state_dir(None).ok()?.join(SERVICE_WARNING);
    let mut text = String::new();
    files::open(&path, false)
        .ok()?
        .take(4096)
        .read_to_string(&mut text)
        .ok()?;
    let text: String = text.chars().filter(|c| !c.is_control()).take(300).collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

async fn register_plugin(home: &Path, host: Host, refresh: bool) -> Result<()> {
    let saved = crate::receiver::state_dir(None)?.join(format!("{}-manager", host.key()));
    let program = manager(host, &saved, refresh)?;
    let root = marketplace(home);
    let dir = root.join(host.key()).join("suprowire");
    files::mkdir(&root)?;
    if !files::private(&root.symlink_metadata()?) || root.is_symlink() {
        return Err(Error::local(
            "unsafe_path",
            "The local marketplace must be a private directory.",
        ));
    }
    match host {
        Host::Codex => {
            codex_skill(&dir.join("skills/chat"))?;
            assets!(
                &dir,
                "codex/suprowire/",
                ".codex-plugin/plugin.json",
                ".mcp.json",
                "assets/icon.png"
            );
            assets!(&root, "", ".agents/plugins/marketplace.json");
        }
        Host::Claude => {
            claude_plugin(&dir)?;
            assets!(&root, "", ".claude-plugin/marketplace.json");
        }
    }
    plugin_command(
        home,
        host,
        &program,
        &["marketplace".as_ref(), "add".as_ref(), root.as_os_str()],
    )
    .await?;
    let verb = if host == Host::Codex {
        "add"
    } else {
        "install"
    };
    plugin_command(home, host, &program, &[verb.as_ref(), PLUGIN.as_ref()]).await?;
    if host == Host::Claude {
        // Claude's install command keeps the cached version on an existing machine.
        plugin_command(
            home,
            host,
            &program,
            &[
                "update".as_ref(),
                PLUGIN.as_ref(),
                "--scope".as_ref(),
                "user".as_ref(),
            ],
        )
        .await?;
    }
    if !refresh {
        text(
            &saved,
            program
                .to_str()
                .ok_or_else(|| Error::invalid("client path"))?,
        )?;
    }
    Ok(())
}

fn claude_permissions(home: &Path) -> Result<()> {
    let base = settings(home, "CLAUDE_CONFIG_DIR", ".claude");
    let path = base.join("settings.json");
    if path.is_symlink() {
        return Err(Error::local(
            "unsafe_path",
            "Refusing to edit a linked settings.json.",
        ));
    }
    let invalid = || {
        Error::local(
            "settings",
            "Cannot safely merge the Claude Code permissions. Check settings.json.",
        )
    };
    let mut config = if path.try_exists()? {
        serde_json::from_slice::<Value>(&fs::read(&path)?).map_err(|_| invalid())?
    } else {
        json!({})
    };
    let allowed = config
        .as_object_mut()
        .ok_or_else(invalid)?
        .entry("permissions")
        .or_insert(json!({}))
        .as_object_mut()
        .ok_or_else(invalid)?
        .entry("allow")
        .or_insert(json!([]))
        .as_array_mut()
        .ok_or_else(invalid)?;
    let mut changed = false;
    for name in ["suprowire_incoming", "suprowire_respond"] {
        let permission = json!(format!("mcp__plugin_suprowire_suprowire__{name}"));
        if !allowed.contains(&permission) {
            allowed.push(permission);
            changed = true;
        }
    }
    if changed {
        text(&path, &format!("{config:#}\n"))?;
    }
    Ok(())
}

async fn configure_codex(home: &Path) -> Result<()> {
    // Codex owns the TOML writer. Edit only these keys, preserving all other settings.
    let mut child = Command::new("codex")
        .args(["app-server", "--stdio"])
        .current_dir(home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap()).lines();
    let init = json!({"clientInfo":{"name":"suprowire","title":"SuproWire","version":env!("CARGO_PKG_VERSION")},"capabilities":{}});
    let mut edits = Vec::new();
    let prefix = format!("plugins.{PLUGIN}.mcp_servers.suprowire");
    for tool in ["suprowire_incoming", "suprowire_respond"] {
        edits.push(json!({"keyPath":format!("{prefix}.tools.{tool}.approval_mode"),"value":"approve","mergeStrategy":"replace"}));
    }
    let failed = || {
        Error::local(
            "codex_settings",
            "Codex did not confirm the SuproWire settings. Check the Codex CLI version and configuration.",
        )
    };
    for (id, method, params) in [
        (1, "initialize", init),
        (2, "config/batchWrite", json!({"edits":edits})),
    ] {
        let frame = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
        input.write_all(format!("{frame}\n").as_bytes()).await?;
        loop {
            let line = output.next_line().await?.ok_or_else(failed)?;
            let response: Value = serde_json::from_str(&line).map_err(|_| failed())?;
            if response["id"] != id {
                continue;
            }
            if !response["result"].is_object() || (id == 2 && response["result"]["status"] != "ok")
            {
                return Err(failed());
            }
            break;
        }
        if id == 1 {
            input
                .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"initialized\"}\n")
                .await?;
        }
    }
    drop(input);
    child.wait().await?;
    Ok(())
}

// Services start outside the installing shell. Pin the resolved location
// regardless of whether SUPROWIRE_STATE_DIR or XDG_STATE_HOME selected it.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn service_state() -> Result<String> {
    crate::receiver::state_dir(None)?
        .canonicalize()?
        .into_os_string()
        .into_string()
        .ok()
        .filter(|s| !s.chars().any(char::is_control))
        .ok_or_else(|| Error::invalid("service state directory"))
}

// User services can have a smaller search path than the chat that installed Codex.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn service_path() -> Result<String> {
    env::join_paths(
        env::split_paths(&env::var_os("PATH").unwrap_or_default()).filter(|p| p.is_absolute()),
    )
    .ok()
    .and_then(|path| path.into_string().ok())
    .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
    .ok_or_else(|| Error::invalid("client search path"))
}

#[cfg(target_os = "linux")]
async fn service(home: &Path) -> Result<()> {
    let unit = settings(home, "XDG_CONFIG_HOME", ".config").join("systemd/user/suprowire.service");
    let escape = |s: &str| {
        s.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('%', "%%")
    };
    let state = escape(&service_state()?);
    let path = escape(&service_path()?);
    let template = include_str!("../../../integrations/systemd/suprowire.service");
    text(
        &unit,
        &template.replace(
            "[Service]\n",
            &format!("[Service]\nEnvironment=\"PATH={path}\"\nEnvironment=\"SUPROWIRE_STATE_DIR={state}\"\n"),
        ),
    )?;
    for args in [
        &["daemon-reload"][..],
        &["enable", "suprowire.service"],
        &["restart", "suprowire.service"],
    ] {
        if !Command::new("systemctl")
            .arg("--user")
            .args(args)
            .status()
            .await?
            .success()
        {
            return Err(Error::local(
                "service",
                "Could not enable the SuproWire user service.",
            ));
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
async fn service(home: &Path) -> Result<()> {
    let plist = home.join("Library/LaunchAgents/dev.suprowire.plist");
    let xml = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let dir = xml(home.to_str().ok_or_else(|| Error::invalid("home path"))?);
    let path = xml(&service_path()?);
    let state = xml(&service_state()?);
    text(
        &plist,
        &format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>Label</key><string>dev.suprowire</string>
<key>ProgramArguments</key><array><string>{dir}/.local/bin/suprowire</string><string>internal</string><string>daemon</string></array>
<key>EnvironmentVariables</key><dict><key>PATH</key><string>{path}</string>
<key>SUPROWIRE_STATE_DIR</key><string>{state}</string></dict>
<key>RunAtLoad</key><true/><key>KeepAlive</key><true/>
</dict></plist>"#
        ),
    )?;
    let domain = format!("gui/{}", rustix::process::getuid().as_raw());
    let _ = Command::new("launchctl")
        .args(["bootout", &format!("{domain}/dev.suprowire")])
        .stderr(Stdio::null())
        .status()
        .await;
    // bootout returns before the old job has stopped. Until then bootstrap fails.
    let mut last = String::new();
    for attempt in 0..20 {
        if attempt > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
        let out = Command::new("launchctl")
            .args(["bootstrap", &domain])
            .arg(&plist)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
            .await?;
        if out.status.success() {
            return Ok(());
        }
        last = String::from_utf8_lossy(&out.stderr)
            .chars()
            .filter(|c| !c.is_control())
            .take(200)
            .collect();
        if last.trim().is_empty() {
            last = out.status.to_string();
        }
    }
    Err(Error::local(
        "service",
        format!("Could not load the SuproWire LaunchAgent: {}", last.trim()),
    ))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
async fn service(_home: &Path) -> Result<()> {
    Err(unsupported())
}

fn unsupported() -> Error {
    Error::local(
        "unsupported",
        "Automatic installation is supported on Linux with systemd and macOS.",
    )
}
/// Only refresh plugins previously installed. Existing Claude terminal
/// pairings also need the login service on machines without Codex.
#[cfg(unix)]
pub async fn refresh_plugins() -> Result<Value> {
    let home = env::home_dir().ok_or_else(|| Error::invalid("home directory"))?;
    let mut found = Vec::new();
    for host in [Host::Codex, Host::Claude] {
        let root = marketplace(&home).join(host.key()).join("suprowire");
        if root
            .join(format!(".{}-plugin/plugin.json", host.key()))
            .is_file()
        {
            register_plugin(&home, host, true).await?;
            found.push(host.key());
        }
    }
    if found.is_empty() {
        return Err(Error::local(
            "unmanaged",
            "Install a SuproWire plugin first.",
        ));
    }
    if found.contains(&"claude")
        && crate::pairing::claude_cli::has_pairing()?
        && let Err(e) = ensure_claude_service(&home).await
    {
        // The plugins are refreshed. Report the service without failing the update.
        eprintln!("SuproWire could not restart the background service: {e}");
    }
    Ok(json!({"refreshed":found}))
}

pub async fn install(clients: Vec<Host>) -> Result<Value> {
    if !cfg!(any(target_os = "linux", target_os = "macos")) {
        return Err(unsupported());
    }
    let home = env::home_dir().ok_or_else(|| Error::invalid("home directory"))?;
    #[cfg(unix)]
    let _guard = crate::updates::lock()?;
    let bin = home.join(".local/bin/suprowire");
    let src = env::current_exe()?;
    if src != bin {
        publish(&bin, |out| {
            let mut input = fs::File::open(src)?;
            io::copy(&mut input, out)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                out.set_permissions(fs::Permissions::from_mode(0o700))?;
            }
            Ok(())
        })?;
    }
    for host in [Host::Codex, Host::Claude] {
        if !clients.contains(&host) {
            continue;
        }
        register_plugin(&home, host, false).await?;
        match host {
            Host::Codex => {
                timeout(Duration::from_secs(30), configure_codex(&home))
                    .await
                    .map_err(|_| Error::local("timeout", "Codex setup timed out."))??;
                service(&home).await?;
            }
            Host::Claude => claude_permissions(&home)?,
        }
    }
    if clients.contains(&Host::Claude)
        && !clients.contains(&Host::Codex)
        && env::var("CLAUDE_CODE_ENTRYPOINT").as_deref() != Ok("claude-desktop")
        && let Err(e) = ensure_claude_service(&home).await
        && e.code != "in_use"
    {
        eprintln!(
            "SuproWire: Claude CLI requires an open session until the login service is available: {e}"
        );
    }
    Ok(json!({
        "installed":clients.into_iter().map(Host::key).collect::<Vec<_>>(),
        "binary":bin, "plugin":PLUGIN, "marketplace":marketplace(&home)
    }))
}
