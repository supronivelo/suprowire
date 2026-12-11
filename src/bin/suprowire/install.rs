//! Install the two optional integrations in the current user's home.
//! Keep credential files, model settings and other MCP servers out of the installation.
use crate::pairing::Host;
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, Write},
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
fn text(path: &Path, body: &str) -> Result<()> {
    publish(path, |f| f.write_all(body.as_bytes()))
}
fn settings(home: &Path, var: &str, default: &str) -> PathBuf {
    env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(default))
}
macro_rules! assets{
    ($root:expr,$folder:literal,$($path:literal),+)=>{{
        let dir=$root;
        if dir.is_symlink(){return Err(Error::local("unsafe_path","The SuproWire integration folder is a symlink."))}
        $(text(&dir.join($path),include_str!(concat!("../../../integrations/",$folder,"/suprowire/",$path)))?;)+
    }}
}

fn claude(home: &Path) -> Result<()> {
    let base = settings(home, "CLAUDE_CONFIG_DIR", ".claude");
    let path = base.join("settings.json");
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
    assets!(
        base.join("skills/suprowire"),
        "claude",
        ".claude-plugin/plugin.json",
        ".mcp.json",
        "monitors/monitors.json",
        "skills/connect/SKILL.md",
        "skills/status/SKILL.md",
        "skills/workspace/SKILL.md",
        "skills/disconnect/SKILL.md"
    );
    if changed {
        text(&path, &format!("{config:#}\n"))?;
    }
    Ok(())
}

async fn configure_codex(home: &Path, bin: &Path) -> Result<()> {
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
    let edits=[("command",json!(bin)),("enabled",json!(true)),("args",json!(["mcp","--paired","codex"])),
        ("tools.suprowire_incoming.approval_mode",json!("approve")),("tools.suprowire_respond.approval_mode",json!("approve"))]
        .map(|(key,value)|json!({"keyPath":format!("mcp_servers.suprowire.{key}"),"value":value,"mergeStrategy":"replace"}));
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

#[cfg(target_os = "linux")]
async fn service(home: &Path) -> Result<()> {
    let unit = settings(home, "XDG_CONFIG_HOME", ".config").join("systemd/user/suprowire.service");
    text(
        &unit,
        include_str!("../../../integrations/systemd/suprowire.service"),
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
    let path = xml(&env::var("PATH").unwrap_or_default());
    text(
        &plist,
        &format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>Label</key><string>dev.suprowire</string>
<key>ProgramArguments</key><array><string>{dir}/.local/bin/suprowire</string><string>daemon</string></array>
<key>EnvironmentVariables</key><dict><key>PATH</key><string>{path}</string></dict>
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
    if !Command::new("launchctl")
        .args(["bootstrap", &domain])
        .arg(plist)
        .status()
        .await?
        .success()
    {
        return Err(Error::local(
            "service",
            "Could not load the SuproWire LaunchAgent.",
        ));
    }
    Ok(())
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
pub async fn install(clients: Vec<Host>) -> Result<Value> {
    if !cfg!(any(target_os = "linux", target_os = "macos")) {
        return Err(unsupported());
    }
    let home = env::home_dir().ok_or_else(|| Error::invalid("home directory"))?;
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
    if clients.contains(&Host::Codex) {
        timeout(Duration::from_secs(30), configure_codex(&home, &bin))
            .await
            .map_err(|_| Error::local("timeout", "Codex setup timed out."))??;
        assets!(
            settings(&home, "CODEX_HOME", ".codex").join("skills/suprowire"),
            "codex",
            "SKILL.md",
            "agents/openai.yaml"
        );
        service(&home).await?;
    }
    if clients.contains(&Host::Claude) {
        claude(&home)?;
    }
    Ok(json!({"installed":clients.into_iter().map(Host::key).collect::<Vec<_>>(),"binary":bin}))
}
