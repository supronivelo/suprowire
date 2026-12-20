//! A paired reader can run in another process before the writer commits.
//! Share only pending references on a read-only local socket. The directory
//! is private, the mailbox lock gives one publisher per generation, and the
//! reader must still check its live pairing and verify the original letter.
use super::direct::Publishing;
use std::{
    collections::HashMap,
    fs,
    io::Read,
    os::unix::{fs::FileTypeExt, net::UnixStream},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use suprowire::{Error, Result};
use tokio::{io::AsyncWriteExt, net::UnixListener, task::JoinHandle, time::timeout};

// One entry per pending mapping in the bounded metadata queue.
const LIMIT: u64 = 512 * 1024;
const TIMEOUT: Duration = Duration::from_secs(2);

fn path(generation: &str) -> Result<PathBuf> {
    let scope = suprowire::sha256(generation);
    Ok(crate::receiver::state_dir(None)?.join(format!("n-{}.sock", &scope[..24])))
}

pub(crate) struct Publisher {
    items: Arc<Mutex<HashMap<String, Publishing>>>,
    listener: JoinHandle<()>,
    path: PathBuf,
}

impl Publisher {
    pub(crate) fn open(generation: &str) -> Option<Arc<Self>> {
        let path = path(generation).ok()?;
        // A killed receiver may have left its socket behind. Never
        // replace a symlink or an unrelated regular file.
        if let Ok(info) = path.symlink_metadata() {
            if !info.file_type().is_socket() {
                return None;
            }
            fs::remove_file(&path).ok()?;
        }
        let socket = UnixListener::bind(&path).ok()?;
        let items = Arc::new(Mutex::new(HashMap::new()));
        let shared = items.clone();
        let listener = tokio::spawn(async move {
            loop {
                let Ok((mut client, _)) = socket.accept().await else {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                };
                // There is no request body and no command channel.
                // Never hold the mutex while communicating with a reader.
                let snapshot: Vec<_> = shared.lock().unwrap().values().cloned().collect();
                if let Ok(bytes) = serde_json::to_vec(&snapshot) {
                    let _ = timeout(TIMEOUT, client.write_all(&bytes)).await;
                }
            }
        });
        Some(Arc::new(Self {
            items,
            listener,
            path,
        }))
    }

    pub(crate) fn insert(&self, item: Publishing) {
        self.items.lock().unwrap().insert(item.mid.clone(), item);
    }

    pub(crate) fn committed(&self, mid: &str) {
        self.items.lock().unwrap().remove(mid);
    }
}

impl Drop for Publisher {
    fn drop(&mut self) {
        self.listener.abort();
        let _ = fs::remove_file(&self.path);
    }
}

pub(crate) fn find(generation: &str, id: &str) -> Result<Option<Publishing>> {
    let path = path(generation)?;
    if !path
        .symlink_metadata()
        .is_ok_and(|m| m.file_type().is_socket())
    {
        return Ok(None);
    }
    let socket = match UnixStream::connect(&path) {
        Ok(socket) => socket,
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Ok(None);
        }
        Err(e) => return Err(e.into()),
    };
    socket.set_read_timeout(Some(TIMEOUT))?;
    let mut bytes = Vec::new();
    socket.take(LIMIT).read_to_end(&mut bytes)?;
    let refs: Vec<Publishing> = serde_json::from_slice(&bytes).map_err(|_| {
        Error::local(
            "notice_pending",
            "The notice is still being published. Try again.",
        )
    })?;
    let tag = super::tag(id);
    Ok(refs.into_iter().find(|item| {
        item.generation == generation && (item.mid == id || tag.is_some() && item.tag == tag)
    }))
}
