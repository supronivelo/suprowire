use crate::client::{Client, bad_response};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use suprowire::{Error, Result, attachment, canonical_id, files, images, sha256};

#[cfg(unix)]
fn directory(root: &Path, relative: &Path) -> Result<File> {
    use rustix::fs::{Mode, OFlags, open, openat};
    use std::path::Component;
    let bad = || Error::invalid("transfer directory");
    if !root.is_absolute() || relative.is_absolute() {
        return Err(bad());
    }
    // Hold each directory by descriptor so renames cannot turn a checked
    // path into a symlink outside the authorized tree.
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::DIRECTORY;
    let mut fd = open("/", flags, Mode::empty()).map_err(|_| bad())?;
    for part in root.components().skip(1).chain(relative.components()) {
        match part {
            Component::Normal(name) => {
                fd = openat(&fd, name, flags, Mode::empty()).map_err(|_| bad())?
            }
            Component::CurDir => {}
            _ => return Err(bad()),
        }
    }
    Ok(File::from(fd))
}

#[cfg(unix)]
fn approved(root: &Path, relative: &Path) -> Result<File> {
    use rustix::fs::{Mode, OFlags, openat};
    use std::os::unix::fs::MetadataExt;
    let bad = || Error::invalid("upload path");
    let name = relative.file_name().ok_or_else(bad)?;
    let dir = directory(root, relative.parent().ok_or_else(bad)?)?;
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let handle = File::from(openat(&dir, name, flags, Mode::empty()).map_err(|_| bad())?);
    if handle.metadata()?.nlink() != 1 {
        return Err(bad());
    }
    Ok(handle)
}

#[cfg(not(unix))]
fn approved(_: &Path, _: &Path) -> Result<File> {
    Err(Error::local(
        "unsupported",
        "Secure directory-based uploads require POSIX.",
    ))
}

// An explicit CLI path is selected by the local user, never by an MCP request.
fn local(path: &Path) -> Result<File> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use rustix::fs::OFlags;
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32);
    }
    if path.is_symlink() {
        return Err(Error::invalid("upload path"));
    }
    Ok(opts.open(path)?)
}

pub(crate) fn file_buffer(size: usize) -> Result<Vec<u8>> {
    let mut buffer = Vec::new();
    buffer.try_reserve_exact(size).map_err(|_| {
        Error::new(
            503,
            "insufficient_memory",
            "Not enough memory to transfer this file.",
        )
    })?;
    Ok(buffer)
}

fn read(mut handle: File, max: usize) -> Result<Vec<u8>> {
    let meta = handle.metadata()?;
    if !meta.is_file() {
        return Err(Error::invalid("upload path"));
    }
    if meta.len() > max as u64 {
        return Err(match max {
            images::MAX_BYTES => Error::invalid("image size"),
            attachment::CLOUD_MAX_BYTES => attachment::cloud_too_large(),
            _ => attachment::too_large(),
        });
    }
    // Read exactly once into the buffer we encrypt. Probing EOF separately
    // avoids growing a full-size allocation just to check for another byte.
    let size = meta.len() as usize;
    let mut data = file_buffer(size)?;
    data.resize(size, 0);
    handle.read_exact(&mut data)?;
    if handle.read(&mut [0])? != 0 {
        return Err(Error::invalid("upload size changed"));
    }
    Ok(data)
}

pub async fn upload_file(
    client: &Client,
    root: Option<PathBuf>,
    path: PathBuf,
    key: String,
) -> Result<Value> {
    send_file(
        client,
        prepare_file(root, path, key, client.file_limit()).await?,
    )
    .await
}

// Keep the checked bytes across sender selection. Never reopen the path.
pub struct PreparedFile(attachment::Upload, Vec<u8>, String);

pub async fn prepare_file(
    root: Option<PathBuf>,
    path: PathBuf,
    key: String,
    max: usize,
) -> Result<PreparedFile> {
    tokio::task::spawn_blocking(move || {
        let filename = path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| Error::invalid("filename"))?
            .to_owned();
        let meta = attachment::Upload {
            filename,
            idempotency_key: key,
        };
        meta.validate()?;
        let file = match root {
            Some(dir) => approved(&dir, &path)?,
            None => local(&path)?,
        };
        let bytes = read(file, max)?;
        let hash = sha256(&bytes);
        Ok(PreparedFile(meta, bytes, hash))
    })
    .await?
}

pub async fn send_file(client: &Client, file: PreparedFile) -> Result<Value> {
    let PreparedFile(meta, data, hash) = file;
    let len = data.len();
    let result = client.upload_file(&meta, data).await?;
    let info = &result["attachment"];
    if !info["id"].as_str().is_some_and(canonical_id)
        || info["filename"] != meta.filename
        || info["mime_type"] != attachment::BINARY
        || info["size_bytes"] != len
        || info["sha256"] != hash
    {
        return Err(bad_response());
    }
    Ok(result)
}

pub enum Destination {
    Path(PathBuf),
    Directory(PathBuf),
}

#[cfg(unix)]
fn save_in_directory(root: &Path, id: &str, data: &[u8]) -> Result<PathBuf> {
    use rustix::fs::{AtFlags, Mode, OFlags, linkat, openat, unlinkat};
    let dir = directory(root, Path::new(""))?;
    if !files::private(&dir.metadata()?) {
        return Err(Error::local(
            "unsafe_path",
            "Use a private download directory with mode 0700.",
        ));
    }
    // The verified UUID is the only external input to the destination name.
    let name = format!("{id}.bin");
    let tmp = format!(".suprowire-{}", uuid::Uuid::new_v4());
    let flags = OFlags::WRONLY | OFlags::CLOEXEC | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW;
    let mut handle = File::from(
        openat(&dir, tmp.as_str(), flags, Mode::from_raw_mode(0o600))
            .map_err(std::io::Error::from)?,
    );
    let result = (|| -> std::io::Result<()> {
        handle.write_all(data)?;
        handle.sync_all()?;
        linkat(&dir, tmp.as_str(), &dir, name.as_str(), AtFlags::empty())?;
        Ok(())
    })();
    unlinkat(&dir, tmp.as_str(), AtFlags::empty()).map_err(std::io::Error::from)?;
    result?;
    dir.sync_all()?;
    Ok(root.join(name))
}

#[cfg(not(unix))]
fn save_in_directory(_: &Path, _: &str, _: &[u8]) -> Result<PathBuf> {
    Err(Error::local(
        "unsupported",
        "Secure directory-based downloads require POSIX.",
    ))
}

// Cancellation drops the async caller but cannot stop a blocking file write.
// Keep the guard inside the worker until publication and temporary file cleanup.
async fn publish_download(save: impl FnOnce() -> Result<Value> + Send + 'static) -> Result<Value> {
    #[cfg(unix)]
    let guard = crate::updates::HANDOFF.read().await;
    tokio::task::spawn_blocking(move || {
        #[cfg(unix)]
        let _guard = guard;
        save()
    })
    .await?
}

pub async fn download(client: &Client, id: String, destination: Destination) -> Result<Value> {
    let (info, bytes) = client.get_file(&id).await?;
    publish_download(move || {
        if info["sha256"] != sha256(&bytes) {
            return Err(Error::local(
                "integrity",
                "Downloaded attachment failed its SHA-256 check.",
            ));
        }
        let path = match destination {
            Destination::Path(path) => {
                let mut temp = tempfile::Builder::new()
                    .prefix(".suprowire-")
                    .tempfile_in(files::parent(&path))?;
                temp.write_all(&bytes)?;
                files::publish(&temp, &path)?;
                path
            }
            Destination::Directory(root) => save_in_directory(&root, &id, &bytes)?,
        };
        Ok(json!({"attachment":info,"path":path.to_string_lossy()}))
    })
    .await
}

#[cfg(all(unix, test))]
#[tokio::test]
async fn cancelled_download_defers_reload_until_cleanup() {
    use crate::updates::HANDOFF;
    use tokio::{
        sync::oneshot,
        time::{Duration, timeout},
    };
    let (started, writing) = oneshot::channel();
    let (finish, wait) = oneshot::channel();
    let task = tokio::spawn(publish_download(move || {
        started.send(()).unwrap();
        wait.blocking_recv().unwrap();
        Ok(Value::Null)
    }));
    writing.await.unwrap();
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert!(HANDOFF.try_write().is_err());
    finish.send(()).unwrap();
    drop(
        timeout(Duration::from_secs(5), HANDOFF.write())
            .await
            .unwrap(),
    );
}

pub fn upload(root: &Path, args: Value) -> Result<(Value, String)> {
    let path = Path::new(
        args["path"]
            .as_str()
            .ok_or_else(|| Error::invalid("path"))?,
    );
    let filename = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| Error::invalid("filename"))?;
    let mime = match path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        _ => return Err(Error::invalid("image type")),
    };
    let bytes = read(approved(root, path)?, images::MAX_BYTES)?;
    images::check(&bytes, mime)?;
    Ok((
        json!({"filename":filename,"mime_type":mime,"data_base64":STANDARD.encode(&bytes),
        "idempotency_key":args["idempotency_key"]}),
        sha256(&bytes),
    ))
}

pub fn verified(result: &mut Value, expected: &str) -> Result<Value> {
    let encoded = result["data_base64"].take();
    let raw = STANDARD
        .decode(encoded.as_str().ok_or_else(bad_response)?)
        .map_err(|_| bad_response())?;
    let info = &result["attachment"];
    let mime = info["mime_type"].as_str().ok_or_else(bad_response)?;
    if info["id"] != expected || info["size_bytes"] != raw.len() || info["sha256"] != sha256(&raw) {
        return Err(bad_response());
    }
    images::check(&raw, mime)?;
    let mut block = json!({"type":"image","mimeType":mime});
    block["data"] = encoded;
    *result = json!({"attachment":info});
    Ok(block)
}
