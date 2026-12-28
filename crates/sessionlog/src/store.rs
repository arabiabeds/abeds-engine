//! The log's files, in the Go service's layout: `catalog.sqlite` lists every session,
//! `days/<day>.sqlite` holds a day's entries, and `archive/<month>.sqlite` the sessions that led to
//! a booking, once their day is deleted.
//!
//! The layout is the retention rule: an old day is one file, and deleting it gives its space back
//! at once, where deleting rows from one large database would not.
//!
//! One process writes a directory. While both services run, each has its own.
//!
//! ```text
//! Recorder -> send -> queue -> write::run, the only writer -> Batch
//! read      catalog first, then the file the session's row names
//! maintain  holds `known`, so no batch runs while a day is deleted
//! ```

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use abeds_foundation::json::rfc3339_nano;
use abeds_foundation::seal::Sealer;
use jiff::Timestamp;
use jiff::tz::Offset;
use laravel::Result;
use laravel::db::{Connection, DatabaseManager};
use tokio::sync::{Mutex, mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::{Entry, Kind, Meta, NewSession, Relation, SessionId};

mod files;
mod maintain;
mod read;
mod transcript;
mod write;

pub use maintain::{BackupReport, Retention};
pub use read::{Filter, Link, LoggedEntry, LoggedSession, Stats};

use files::Files;
use write::Known;

/// How bodies are stored. The name and the key version stand beside every body, so that another way
/// can be added without rewriting the files.
const ENCODING: &str = "gzip+aesgcm";
const KEY_VERSION: i64 = 1;

/// How many changes may wait for the writer, and how long a request waits for a place among them.
/// After that the change is lost: a slow disk must not slow a booking down.
const QUEUE: usize = 4096;
const QUEUE_PATIENCE: Duration = Duration::from_secs(2);

/// Where the log is and how much it keeps.
#[derive(Clone, Debug)]
pub struct Settings {
    pub directory: PathBuf,
    /// How many days a session without a booking is kept. At least one: [`Store::open`] refuses less,
    /// because the first retention pass would delete the days that are still being written.
    pub retention_days: i64,
    /// How much of one body is kept.
    pub max_body: usize,
}

impl Settings {
    #[must_use]
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
            retention_days: 30,
            // A Juniper answer for 500 hotels is 0.2 to 2 MB, so this cuts only what is out of the
            // ordinary.
            max_body: 4 << 20,
        }
    }
}

/// The log. Clones share it.
#[derive(Clone)]
pub struct Store(Arc<Shared>);

struct Shared {
    settings: Settings,
    sealer: Sealer,
    catalog: Connection,
    files: Files,
    /// What the writer remembers of the sessions it wrote. Held during a batch and during the
    /// deletion of a day, so that the two never touch one file together.
    known: Mutex<Known>,
    queue: mpsc::Sender<Op>,
    dropped: AtomicU64,
    writer: Mutex<Option<JoinHandle<()>>>,
}

/// One queued change.
pub(crate) enum Op {
    Start {
        id: SessionId,
        session: NewSession,
        at: Timestamp,
    },
    Write {
        id: SessionId,
        step: i64,
        write: Write,
    },
    /// Answered once everything queued before it is written.
    Flush(oneshot::Sender<()>),
    Close,
}

pub(crate) enum Write {
    Entry(Entry),
    Kind(Kind),
    Summary(Meta),
    Finish {
        succeeded: bool,
        at: Timestamp,
    },
    Link {
        itinerary_id: String,
        relation: Relation,
        at: Timestamp,
    },
}

impl Store {
    /// Opens the log, creating what is missing, and starts its writer. `sealer` encrypts the
    /// bodies. Open a directory once: two writers would give two entries the same number.
    pub async fn open(databases: Arc<DatabaseManager>, sealer: Sealer, settings: Settings) -> Result<Self> {
        if settings.retention_days <= 0 || settings.max_body == 0 {
            return Err(laravel::Error::msg(format!(
                "SESSION_LOG_RETENTION_DAYS and SESSION_LOG_MAX_BODY_BYTES must be greater than zero, got {} and {}",
                settings.retention_days, settings.max_body
            )));
        }
        let files = Files::new(databases, settings.directory.clone());
        let catalog = files.open_catalog().await?;
        let (queue, queued) = mpsc::channel(QUEUE);
        let store = Self(Arc::new(Shared {
            settings,
            sealer,
            catalog,
            files,
            known: Mutex::default(),
            queue,
            dropped: AtomicU64::new(0),
            writer: Mutex::new(None),
        }));
        *store.0.writer.lock().await = Some(tokio::spawn(write::run(store.clone(), queued)));
        Ok(store)
    }

    /// Queues a change. Writing never holds a request up for long: a queue that stays full drops
    /// the change and counts it. The first loss is logged and then every hundredth.
    pub(crate) async fn send(&self, op: Op) {
        if self.0.queue.send_timeout(op, QUEUE_PATIENCE).await.is_ok() {
            return;
        }
        let dropped = self.0.dropped.fetch_add(1, Ordering::Relaxed) + 1;
        if dropped == 1 || dropped.is_multiple_of(100) {
            tracing::error!(
                dropped,
                "the session log is not keeping up, or closed; dropping entries"
            );
        }
    }

    /// Waits until everything queued so far is written, or has failed to be.
    pub async fn flush(&self) {
        let (written, wait) = oneshot::channel();
        if self.0.queue.send(Op::Flush(written)).await.is_ok() {
            let _ = wait.await;
        }
    }

    /// Writes what is queued and stops. Later changes are dropped. What is still queued when the
    /// process ends without this or [`flush`](Self::flush) is lost.
    pub async fn close(&self) {
        let Some(writer) = self.0.writer.lock().await.take() else {
            return;
        };
        if self.0.queue.send(Op::Close).await.is_ok() {
            let _ = writer.await;
        }
        self.0.files.close_all().await;
        self.0.catalog.close().await;
    }

    pub(crate) fn max_body(&self) -> usize {
        self.0.settings.max_body
    }
}

/// Times are stored as Go writes them, in UTC.
fn time_text(at: Timestamp) -> String {
    rfc3339_nano(at, Offset::UTC)
}
