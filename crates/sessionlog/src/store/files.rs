//! The SQLite files of the log: their schema, and the few that are open.
//!
//! A file is named relative to the log's directory (`days/2026-03-01.sqlite`), and the catalog
//! stores these names. The directory itself can therefore move.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use jiff::civil::Date;
use laravel::Result;
use laravel::config::database::ConnectionConfig;
use laravel::db::{Connection, DatabaseManager};
use tokio::sync::Mutex;

pub(super) const CATALOG: &str = "catalog.sqlite";
pub(super) const DAYS: &str = "days";
pub(super) const ARCHIVE: &str = "archive";

/// Each open file costs its connections, so only the latest few stay open.
const MAX_OPEN: usize = 8;

/// The list of all sessions. `file` says where a session's entries are now: retention changes it
/// when it moves them to the archive. `day` stays the day the session started.
const CATALOG_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS sessions (
    id TEXT PRIMARY KEY,
    day TEXT NOT NULL,
    file TEXT NOT NULL,
    kind TEXT NOT NULL,
    status TEXT NOT NULL,
    principal TEXT NOT NULL,
    client_id TEXT NOT NULL DEFAULT '',
    organization_id INTEGER NOT NULL DEFAULT 0,
    itinerary_id TEXT NOT NULL DEFAULT '',
    supplier_codes TEXT NOT NULL DEFAULT '',
    summary TEXT NOT NULL DEFAULT '{}',
    started_at TEXT NOT NULL,
    last_at TEXT NOT NULL,
    steps INTEGER NOT NULL DEFAULT 0,
    bytes INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_sessions_started ON sessions(started_at DESC);
CREATE INDEX IF NOT EXISTS idx_sessions_day ON sessions(day);
CREATE INDEX IF NOT EXISTS idx_sessions_itinerary ON sessions(itinerary_id) WHERE itinerary_id <> '';
CREATE INDEX IF NOT EXISTS idx_sessions_principal ON sessions(principal, started_at DESC);
CREATE TABLE IF NOT EXISTS booking_links (
    itinerary_id TEXT NOT NULL,
    session_id TEXT NOT NULL,
    relation TEXT NOT NULL,
    at TEXT NOT NULL,
    PRIMARY KEY (itinerary_id, session_id)
);
CREATE INDEX IF NOT EXISTS idx_links_session ON booking_links(session_id);
";

/// A day file and an archive file have the same schema, so sessions are copied from one into the
/// other column by column. The sessions are repeated here, so a file can be read without its
/// catalog.
const FILE_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS sessions (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    status TEXT NOT NULL,
    principal TEXT NOT NULL,
    client_id TEXT NOT NULL DEFAULT '',
    organization_id INTEGER NOT NULL DEFAULT 0,
    itinerary_id TEXT NOT NULL DEFAULT '',
    supplier_codes TEXT NOT NULL DEFAULT '',
    summary TEXT NOT NULL DEFAULT '{}',
    started_at TEXT NOT NULL,
    last_at TEXT NOT NULL,
    steps INTEGER NOT NULL DEFAULT 0,
    bytes INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS entries (
    session_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    step INTEGER NOT NULL,
    at TEXT NOT NULL,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    supplier TEXT NOT NULL DEFAULT '',
    status INTEGER NOT NULL DEFAULT 0,
    duration_ms INTEGER NOT NULL DEFAULT 0,
    content_type TEXT NOT NULL DEFAULT '',
    size INTEGER NOT NULL DEFAULT 0,
    truncated INTEGER NOT NULL DEFAULT 0,
    meta TEXT NOT NULL DEFAULT '{}',
    encoding TEXT NOT NULL DEFAULT '',
    key_version INTEGER NOT NULL DEFAULT 0,
    body BLOB,
    PRIMARY KEY (session_id, seq)
);
";

pub(super) struct Files {
    databases: Arc<DatabaseManager>,
    directory: PathBuf,
    /// The least recently used first.
    open: Mutex<Vec<(String, Connection)>>,
}

impl Files {
    pub fn new(databases: Arc<DatabaseManager>, directory: PathBuf) -> Self {
        Self {
            databases,
            directory,
            open: Mutex::default(),
        }
    }

    pub async fn open_catalog(&self) -> Result<Connection> {
        for directory in [self.directory.clone(), self.path(DAYS), self.path(ARCHIVE)] {
            tokio::fs::create_dir_all(directory).await?;
        }
        let catalog = self.connect(CATALOG)?;
        catalog.query(CATALOG_SCHEMA).unprepared().await?;
        Ok(catalog)
    }

    /// Opens a day or archive file, creating it when it is missing. The least recently used one
    /// makes room for it.
    pub async fn open(&self, file: &str) -> Result<Connection> {
        let mut open = self.open.lock().await;
        if let Some(index) = open.iter().position(|(name, _)| name == file) {
            let found = open.remove(index);
            let connection = found.1.clone();
            open.push(found);
            return Ok(connection);
        }

        let connection = self.connect(file)?;
        connection.query(FILE_SCHEMA).unprepared().await?;
        if open.len() == MAX_OPEN {
            open.remove(0);
        }
        open.push((file.to_owned(), connection.clone()));
        Ok(connection)
    }

    /// Opens a file for reading, or answers `None` when its day is deleted. [`open`](Self::open)
    /// would create it again, empty.
    pub async fn open_existing(&self, file: &str) -> Result<Option<Connection>> {
        if tokio::fs::try_exists(self.path(file)).await? {
            Ok(Some(self.open(file).await?))
        } else {
            Ok(None)
        }
    }

    /// Closes a file, which has to happen before it is deleted: an open connection would go on
    /// writing into the deleted one.
    pub async fn close(&self, file: &str) {
        let mut open = self.open.lock().await;
        if let Some(index) = open.iter().position(|(name, _)| name == file) {
            open.remove(index).1.close().await;
        }
    }

    pub async fn close_all(&self) {
        for (_, connection) in self.open.lock().await.drain(..) {
            connection.close().await;
        }
    }

    pub fn path(&self, file: &str) -> PathBuf {
        self.directory.join(file)
    }

    /// Every file of the log, as names relative to its directory.
    pub async fn list(&self) -> Result<Vec<String>> {
        let mut files = Vec::new();
        if tokio::fs::try_exists(self.path(CATALOG)).await? {
            files.push(CATALOG.to_owned());
        }
        for directory in [DAYS, ARCHIVE] {
            for name in databases_in(&self.path(directory)).await? {
                files.push(format!("{directory}/{name}.sqlite"));
            }
        }
        Ok(files)
    }

    // The driver's defaults are the Go service's settings: write-ahead log, synchronous NORMAL.
    // Four connections, so that reading a session does not wait for the writer.
    fn connect(&self, file: &str) -> Result<Connection> {
        self.databases.connect(self.config(file).max_connections(4))
    }

    /// A handle with a single connection, so that a database attached to it stays attached.
    pub fn connect_alone(&self, file: &str) -> Result<Connection> {
        self.databases.connect(self.config(file).max_connections(1))
    }

    fn config(&self, file: &str) -> ConnectionConfig {
        let path = self.path(file);
        ConnectionConfig::new(format!("sqlite://{}?mode=rwc&busy_timeout=5000", path.display()))
    }
}

/// The names of a directory's databases without their ending, sorted: for days, oldest first.
pub(super) async fn databases_in(directory: &Path) -> Result<Vec<String>> {
    let mut names = Vec::new();
    let mut entries = tokio::fs::read_dir(directory).await?;
    while let Some(entry) = entries.next_entry().await? {
        let name = entry.file_name();
        if let Some(name) = name.to_str().and_then(|name| name.strip_suffix(".sqlite")) {
            names.push(name.to_owned());
        }
    }
    names.sort_unstable();
    Ok(names)
}

pub(super) fn day_file(day: Date) -> String {
    format!("{DAYS}/{}.sqlite", day.strftime("%Y-%m-%d"))
}

pub(super) fn archive_file(day: Date) -> String {
    format!("{ARCHIVE}/{}.sqlite", day.strftime("%Y-%m"))
}
