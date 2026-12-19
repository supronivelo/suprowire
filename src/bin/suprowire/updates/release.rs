//! Fetch only from the official project. Never accept a URL, key, command or
//! checksum from a mailbox, chat, or self-hosted server.
use super::{installed, stable};
use crate::install;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::signature::{ED25519, UnparsedPublicKey};
use serde_json::Value;
use std::{
    env, fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use suprowire::{Error, Result, VERSION, sha256};
use tokio::{process::Command, time::timeout};

const PROJECT: &str = "supronivelo/suprowire";
const PUBLIC_KEY: &str = include_str!("../release.pub");

fn invalid() -> Error {
    Error::local(
        "verification_failed",
        "Release verification failed. The installed client was kept.",
    )
}
fn unavailable() -> Error {
    Error::local(
        "release_unavailable",
        "The matching stable SuproWire release could not be downloaded.",
    )
}
fn plugin_failed() -> Error {
    Error::local(
        "plugin_update_failed",
        "Could not refresh the installed plugins. Check the client CLIs and retry the update.",
    )
}

fn archive_name(version: &str) -> Result<String> {
    let platform = match env::consts::OS {
        "linux" => "linux-musl",
        "macos" => "macos",
        _ => return Err(Error::invalid("platform")),
    };
    let arch = env::consts::ARCH;
    if !matches!(arch, "aarch64" | "x86_64") || stable(version).is_none() {
        return Err(Error::invalid("release"));
    }
    Ok(format!("suprowire-{version}-{arch}-{platform}"))
}

fn published(metadata: &[u8], version: &str) -> bool {
    serde_json::from_slice::<Value>(metadata).is_ok_and(|v| {
        v["tag_name"] == format!("v{version}")
            && v["draft"] == false
            && v["prerelease"] == false
            && v["published_at"].is_string()
    })
}

fn verified_digest<'a>(
    public_key: &str,
    sums: &'a [u8],
    signature: &[u8],
    filename: &str,
) -> Result<&'a str> {
    let key = URL_SAFE_NO_PAD
        .decode(public_key.trim())
        .map_err(|_| invalid())?;
    UnparsedPublicKey::new(&ED25519, key)
        .verify(sums, signature)
        .map_err(|_| invalid())?;
    let mut entries = std::str::from_utf8(sums)
        .map_err(|_| invalid())?
        .lines()
        .filter_map(|line| line.split_once("  "))
        .filter(|(_, name)| *name == filename);
    let (digest, _) = entries.next().ok_or_else(invalid)?;
    if entries.next().is_some()
        || digest.len() != 64
        || !digest.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(invalid());
    }
    Ok(digest)
}

// Use the system tools also used by the bootstrap installer. Ignore user
// configuration and deny cleartext redirects. These requests have no bearer.
async fn download(url: &str, dest: &Path, limit: u64) -> Result<()> {
    let mut curl = Command::new("/usr/bin/curl");
    curl.env_clear()
        .args([
            "-q",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--tlsv1.2",
            "--fail",
            "--silent",
            "--location",
            "--max-redirs",
            "5",
            "--max-time",
            "90",
            "--connect-timeout",
            "10",
            "--max-filesize",
            &limit.to_string(),
            "--output",
        ])
        .arg(dest)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    if !matches!(timeout(Duration::from_secs(95),curl.status()).await,Ok(Ok(s)) if s.success())
        || dest.metadata()?.len() > limit
    {
        return Err(unavailable());
    }
    Ok(())
}

async fn fetch(dir: &Path, version: &str) -> Result<PathBuf> {
    let name = archive_name(version)?;
    let archive = format!("{name}.tar.gz");
    let base = format!("https://github.com/{PROJECT}/releases/download/v{version}");
    let metadata = dir.join("release.json");
    download(
        &format!("https://api.github.com/repos/{PROJECT}/releases/tags/v{version}"),
        &metadata,
        512 * 1024,
    )
    .await?;
    if !published(&fs::read(metadata)?, version) {
        return Err(unavailable());
    }
    let sums = dir.join("SHA256SUMS");
    let sig = dir.join("SHA256SUMS.sig");
    download(&format!("{base}/SHA256SUMS"), &sums, 8192).await?;
    download(&format!("{base}/SHA256SUMS.sig"), &sig, 64).await?;
    let bytes = fs::read(sums)?;
    let digest = verified_digest(PUBLIC_KEY, &bytes, &fs::read(sig)?, &archive)?;
    let path = dir.join(&archive);
    download(&format!("{base}/{archive}"), &path, 64 * 1024 * 1024).await?;
    unpack(dir, version, &path, digest).await
}

async fn unpack(dir: &Path, version: &str, path: &Path, digest: &str) -> Result<PathBuf> {
    let name = archive_name(version)?;
    if sha256(fs::read(path)?) != digest {
        return Err(invalid());
    }

    // Unpack a single signed member to stdout. Archive paths are never used
    // as filesystem destinations.
    let candidate = dir.join("suprowire");
    let out = fs::File::create_new(&candidate)?;
    let mut tar = Command::new("/usr/bin/tar");
    tar.env_clear()
        .arg("-xOzf")
        .arg(path)
        .arg(format!("{name}/bin/suprowire"))
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(Stdio::null())
        .kill_on_drop(true);
    if !matches!(timeout(Duration::from_secs(30),tar.status()).await,Ok(Ok(s)) if s.success()) {
        return Err(invalid());
    }
    drop(tar); // Close the writable descriptor before checking the executable.
    fs::set_permissions(&candidate, fs::Permissions::from_mode(0o700))?;
    fs::File::open(&candidate)?.sync_all()?;
    let output = timeout(
        Duration::from_secs(8),
        Command::new(&candidate)
            .arg("--version")
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| invalid())??;
    if !output.status.success() || output.stdout != format!("suprowire {version}\n").as_bytes() {
        return Err(invalid());
    }
    Ok(candidate)
}

async fn activate(candidate: &Path, bin: &Path) -> Result<()> {
    let mut command = Command::new(candidate);
    command
        .args(["internal", "refresh-plugins"])
        .current_dir(env::home_dir().ok_or_else(plugin_failed)?)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        // Keep its warnings, such as a background service that did not
        // restart, in the update's own log.
        .stderr(Stdio::inherit())
        .kill_on_drop(true);
    if matches!(timeout(Duration::from_secs(320), command.status()).await,Ok(Ok(s)) if s.success())
        && fs::rename(candidate, bin).is_ok()
    {
        return Ok(());
    }
    Err(plugin_failed())
}

pub(super) async fn apply(version: &str, bin: &Path) -> Result<()> {
    if stable(version).ok_or_else(invalid)? <= stable(VERSION).ok_or_else(invalid)? {
        return Err(invalid());
    }
    let staging = tempfile::Builder::new()
        .prefix(".suprowire-update-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(bin.parent().ok_or_else(invalid)?)?;
    let candidate = fetch(staging.path(), version).await?;
    // Re-check the executable after network I/O, before changing any plugin.
    if installed()? != bin {
        return Err(invalid());
    }
    let result = activate(&candidate, bin).await;
    if result.is_err() {
        // A later plugin can fail after the first one was refreshed. Restore
        // the embedded catalog and ask the hosts to reload the old release.
        let _ = install::refresh_plugins().await;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use serde_json::json;
    #[test]
    fn verifies_the_publisher_and_exact_version_and_platform() {
        assert_eq!(URL_SAFE_NO_PAD.decode(PUBLIC_KEY.trim()).unwrap().len(), 32);
        let pair = Ed25519KeyPair::from_seed_unchecked(&[23; 32]).unwrap();
        let key = URL_SAFE_NO_PAD.encode(pair.public_key().as_ref());
        let hash = sha256("package");
        let archive = "suprowire-1.0.0-x86_64-macos.tar.gz";
        let line = format!("{hash}  {archive}\n");
        let bytes = line.as_bytes();
        let sig = pair.sign(bytes);
        let verify = |public: &str, file: &str| verified_digest(public, bytes, sig.as_ref(), file);
        assert_eq!(verify(&key, archive).unwrap(), hash);
        assert!(verify(PUBLIC_KEY, archive).is_err());
        assert!(verify(&key, "suprowire-1.0.1-x86_64-macos.tar.gz").is_err());
        assert!(verify(&key, "suprowire-1.0.0-aarch64-macos.tar.gz").is_err());
        let twice = line.repeat(2);
        assert!(verified_digest(&key, twice.as_bytes(), sig.as_ref(), archive).is_err());
        assert!(
            verified_digest(
                &key,
                twice.as_bytes(),
                pair.sign(twice.as_bytes()).as_ref(),
                archive
            )
            .is_err()
        );
        assert!(verified_digest(&key, bytes, &[], archive).is_err());
    }
    #[test]
    fn rejects_drafts_and_previews_even_with_stable_looking_tags() {
        let mut metadata = json!({"tag_name":"v1.0.0","draft":false,"prerelease":false,"published_at":"2026-01-01"});
        let matches = |v: &Value| published(v.to_string().as_bytes(), "1.0.0");
        assert!(matches(&metadata));
        for key in ["draft", "prerelease"] {
            metadata[key] = json!(true);
            assert!(!matches(&metadata));
            metadata[key] = json!(false);
        }
        metadata["tag_name"] = json!("v2.0.0");
        assert!(!matches(&metadata));
    }
    #[tokio::test]
    async fn archive_integrity_and_plugin_refresh_both_precede_replacement() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let name = archive_name("1.0.0").unwrap();
        let folder = dir.join(&name).join("bin");
        fs::create_dir_all(&folder).unwrap();
        let bin = dir.join("old");
        let path = dir.join("archive.tar.gz");
        fs::write(&bin, "original").unwrap();
        for code in [1, 0] {
            let script = format!(
                "#!/bin/sh\ncase \"$1 $2\" in '--version ') echo 'suprowire 1.0.0';; 'internal refresh-plugins') exit {code};; *) exit 99;; esac\n"
            );
            fs::write(folder.join("suprowire"), &script).unwrap();
            assert!(
                std::process::Command::new("/usr/bin/tar")
                    .current_dir(dir)
                    .args(["-czf", "archive.tar.gz", &name])
                    .status()
                    .unwrap()
                    .success()
            );
            let hash = sha256(fs::read(&path).unwrap());
            assert!(
                unpack(dir, "1.0.0", &path, &sha256("changed"))
                    .await
                    .is_err()
            );
            let candidate = unpack(dir, "1.0.0", &path, &hash).await.unwrap();
            let activated = activate(&candidate, &bin).await;
            if code != 0 {
                assert!(activated.is_err());
                assert_eq!(fs::read_to_string(&bin).unwrap(), "original");
                fs::remove_file(candidate).unwrap();
            } else {
                activated.unwrap();
                assert_eq!(fs::read_to_string(&bin).unwrap(), script);
            }
        }
        assert!(apply("0.0.1", &bin).await.is_err());
    }
}
