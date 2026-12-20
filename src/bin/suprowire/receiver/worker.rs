//! The supervisor also scans the local directory, starts host processes and
//! installs updates. Keep the live mailboxes on a separate shared reactor.
//! Only active operations use blocking workers, never one idle thread per chat.
use super::live;
use std::{fs::File, path::PathBuf, time::Duration};
use suprowire::{Error, Result};
use tokio::{
    runtime::{Builder, Handle, Runtime},
    sync::watch,
    time::sleep,
};

pub(crate) struct Mailboxes(Option<Runtime>);

impl Mailboxes {
    pub(crate) fn new() -> Result<Self> {
        let runtime = Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("suprowire-inbox")
            .enable_all()
            .build()?;
        Ok(Self(Some(runtime)))
    }

    pub(crate) fn handle(&self) -> &Handle {
        self.0.as_ref().unwrap().handle()
    }
}

impl Drop for Mailboxes {
    fn drop(&mut self) {
        // The supervisor itself runs inside Tokio.
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}

/// Run one ordered operation containing synchronous filesystem/SQLite calls.
/// The async parts (HTTP, host queue, timers) use the originating reactor.
/// Dropping the caller cancels at the next yield, including when a job was
/// waiting for a worker. A synchronous commit already in progress finishes.
pub(crate) async fn run<T: Send + 'static>(
    operation: impl Future<Output = Result<T>> + Send + 'static,
) -> Result<T> {
    let (guard, cancelled) = tokio::sync::oneshot::channel::<()>();
    let result = tokio::task::spawn_blocking(move || {
        Handle::current().block_on(async {
            tokio::select! {
                biased;
                _ = cancelled => Err(Error::local("receiver_stopped", "Receiver stopped.")),
                result = operation => result,
            }
        })
    })
    .await?;
    drop(guard);
    result
}

/// One replaceable observation per live receiver. Other processes (status,
/// desktop and activity) read a snapshot. Keep the session lock until the last
/// write completes so a retired writer cannot overwrite its successor.
pub(super) fn observations(dir: PathBuf, generation: String, guard: File) -> watch::Sender<String> {
    let (status, mut changes) = watch::channel("connecting".to_owned());
    changes.mark_changed();
    tokio::spawn(async move {
        let _guard = guard;
        while changes.changed().await.is_ok() {
            // Connecting followed immediately by ready needs just one snapshot.
            sleep(Duration::from_millis(50)).await;
            let state = changes.borrow_and_update().clone();
            let generation = generation.clone();
            let dir = dir.clone();
            if !matches!(
                tokio::task::spawn_blocking(move || live::save(&dir, &generation, &state)).await,
                Ok(Ok(()))
            ) {
                eprintln!("SuproWire could not save receiver status.");
            }
        }
    });
    status
}

/// Only the most recent contiguous position matters. Keep the mailbox lock
/// through the last write, including a commit outliving a cancelled receiver.
/// A pending ambiguity is resolved explicitly and must never be overwritten.
pub(super) fn checkpoints(
    db: rusqlite::Connection,
    guard: std::sync::Arc<File>,
    cursor: i64,
) -> watch::Sender<i64> {
    let (positions, mut changes) = watch::channel(cursor);
    tokio::spawn(async move {
        let mut state = (db, guard);
        while changes.changed().await.is_ok() {
            let seq = *changes.borrow_and_update();
            let Ok((returned, saved)) = tokio::task::spawn_blocking(move || {
                let saved = state.0.execute(
                    "UPDATE progress SET cursor=?1 WHERE id=1 AND cursor<?1 AND pending_id IS NULL",
                    [seq],
                );
                (state, saved)
            })
            .await
            else {
                break;
            };
            state = returned;
            if let Err(e) = saved {
                eprintln!("SuproWire could not save inbox position, retrying: {e}");
                if changes.has_changed().is_err() {
                    break;
                }
                sleep(Duration::from_secs(1)).await;
                changes.mark_changed();
            }
        }
    });
    positions
}

// A mailbox has one ordered writer for local metadata. Only idempotent
// operations belong here. In particular never retry a host submission.
// Bound memory during an extended outage. The server holds any backlog.
type Save = Box<dyn Fn() -> Result<()> + Send>;

enum Write {
    Save(Save),
    Advance(i64),
}

pub(crate) struct Writes(tokio::sync::mpsc::Sender<Write>);

impl Writes {
    pub(super) fn new(positions: watch::Sender<i64>) -> Self {
        let (send, mut pending) = tokio::sync::mpsc::channel(1024);
        tokio::spawn(async move {
            while let Some(write) = pending.recv().await {
                let mut save = match write {
                    Write::Advance(seq) => {
                        if positions.send(seq).is_err() {
                            break;
                        }
                        continue;
                    }
                    Write::Save(save) => save,
                };
                loop {
                    let Ok((returned, result)) = tokio::task::spawn_blocking(move || {
                        let result = save();
                        (save, result)
                    })
                    .await
                    else {
                        return;
                    };
                    match result {
                        Ok(()) => break,
                        Err(e) => {
                            eprintln!("SuproWire could not save delivery metadata: {e}");
                            if pending.is_closed() {
                                return;
                            }
                            let delay = if crate::pairing::busy(&e) {
                                Duration::from_millis(250)
                            } else if e.sqlite.is_some_and(|s| {
                                matches!(
                                    s.code,
                                    rusqlite::ErrorCode::SystemIoFailure
                                        | rusqlite::ErrorCode::DiskFull
                                )
                            }) {
                                // Keep later checkpoints behind the failed write.
                                Duration::from_secs(2)
                            } else {
                                return;
                            };
                            save = returned;
                            sleep(delay).await;
                        }
                    }
                }
            }
        });
        Self(send)
    }

    async fn send(&self, write: Write) -> Result<()> {
        self.0
            .send(write)
            .await
            .map_err(|_| Error::local("storage_unavailable", "The mailbox writer stopped."))
    }

    pub(crate) async fn save(&self, save: impl Fn() -> Result<()> + Send + 'static) -> Result<()> {
        self.send(Write::Save(Box::new(save))).await
    }

    pub(super) async fn advance(&self, seq: i64) -> Result<()> {
        self.send(Write::Advance(seq)).await
    }
}

#[cfg(test)]
#[tokio::test]
async fn a_transient_io_error_retries_metadata_before_advancing() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let (positions, mut cursor) = watch::channel(0);
    let writer = Writes::new(positions);
    let attempts = Arc::new(AtomicUsize::new(0));
    let count = attempts.clone();
    writer
        .save(move || {
            if count.fetch_add(1, Ordering::SeqCst) == 0 {
                return Err(rusqlite::Error::SqliteFailure(
                    rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_IOERR),
                    None,
                )
                .into());
            }
            Ok(())
        })
        .await
        .unwrap();
    writer.advance(7).await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), cursor.changed())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
    assert_eq!(*cursor.borrow(), 7);
}
