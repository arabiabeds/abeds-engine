//! Retention and backup. Both can stop anywhere and be run again.
//!
//! A day past the retention period goes in this order:
//!
//! 1. its booked sessions are copied into the month's archive,
//! 2. the catalog points them there,
//! 3. the catalog forgets the day's other sessions,
//! 4. the day file is deleted.
//!
//! Each step ends before the next begins, so wherever a pass stops, a booked session is in the file
//! the catalog names. The next pass finds the day file still there and does the rest.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan as _};
use laravel::Result;
use laravel::db;
use serde::Serialize;

use super::Store;
use super::files::{ARCHIVE, CATALOG, DAYS, archive_file, databases_in, day_file};

/// What one retention pass did.
#[derive(Debug, Default, Serialize)]
pub struct Retention {
    pub days_deleted: usize,
    pub sessions_archived: u64,
    pub sessions_deleted: u64,
    pub bytes_freed: u64,
    /// The days that stay for the next pass, with the reason.
    pub failures: Vec<String>,
}

/// What one backup did. The names are the log's own, relative to its directory.
#[derive(Debug, Default, Serialize)]
pub struct BackupReport {
    pub copied: Vec<String>,
    /// Files that did not change since their copy.
    pub skipped: usize,
    pub pruned: Vec<String>,
    pub bytes: u64,
}

impl Store {
    /// Deletes the days past the retention period, after moving the sessions that led to a booking
    /// into their month's archive. A pass that was interrupted is simply repeated.
    ///
    /// A day that fails stays for the next pass and does not stop the others.
    pub async fn maintain(&self, now: Timestamp) -> Result<Retention> {
        let first_kept = days_before(now, self.0.settings.retention_days)?;
        let mut report = Retention::default();
        for name in databases_in(&self.0.files.path(DAYS)).await? {
            let Ok(day) = name.parse::<Date>() else { continue };
            if day >= first_kept {
                break;
            }
            if let Err(error) = self.retire(day, &mut report).await {
                tracing::error!(%error, %day, "a day of the session log was not deleted");
                report.failures.push(format!("{day}: {error}"));
            }
        }
        Ok(report)
    }

    /// One day. A session counts as booked when it made a booking or touched one.
    async fn retire(&self, day: Date, report: &mut Retention) -> Result<()> {
        // Holding this keeps the writer away from the file...
        let mut known = self.0.known.lock().await;
        let (file, archive) = (day_file(day), archive_file(day));
        let (path, day) = (self.0.files.path(&file), day.to_string());
        let size = tokio::fs::metadata(&path).await?.len();

        // The archive is opened only for a day that needs it, so no month gets an empty file.
        let linked = db::query!(
            self.0.catalog,
            "SELECT count(*) FROM sessions
             WHERE day = {day} AND (itinerary_id <> '' OR id IN (SELECT session_id FROM booking_links))"
        )
        .scalar::<i64>()
        .await?
        .unwrap_or(0);
        if linked > 0 {
            self.archive(&day, &file, &archive).await?;
        }
        let deleted = db::query!(
            self.0.catalog,
            "DELETE FROM sessions WHERE day = {day} AND file = {file}"
        )
        .delete()
        .await?;
        known.forget_all();

        self.0.files.close(&file).await;
        for suffix in ["", "-wal", "-shm"] {
            remove_if_exists(&with_suffix(&path, suffix)).await?;
        }
        report.days_deleted += 1;
        report.sessions_archived += u64::try_from(linked)?;
        report.sessions_deleted += deleted;
        report.bytes_freed += size;
        Ok(())
    }

    /// Copies a day's booked sessions into the archive, and points the catalog there.
    ///
    /// SQLite copies from file to file, on a connection of its own with the archive and the catalog
    /// attached, so no entry is read into this code. `INSERT OR IGNORE` skips what an interrupted
    /// pass copied already.
    async fn archive(&self, day: &str, file: &str, archive: &str) -> Result<()> {
        self.0.files.open(archive).await?;
        let source = self.0.files.connect_alone(file)?;
        let archived = self.0.files.path(archive).display().to_string();
        let catalog = self.0.files.path(CATALOG).display().to_string();
        db::query!(source, "ATTACH DATABASE {archived} AS archive")
            .statement()
            .await?;
        db::query!(source, "ATTACH DATABASE {catalog} AS catalog")
            .statement()
            .await?;

        let copied = source
            .transaction(async |tx| {
                db::query!(
                    tx,
                    "CREATE TEMP TABLE linked AS SELECT id FROM catalog.sessions
                     WHERE day = {day} AND (itinerary_id <> '' OR id IN (SELECT session_id FROM catalog.booking_links))"
                )
                .statement()
                .await?;
                db::query!(
                    tx,
                    "INSERT OR IGNORE INTO archive.sessions
                     SELECT * FROM main.sessions WHERE id IN (SELECT id FROM linked)"
                )
                .insert()
                .await?;
                db::query!(
                    tx,
                    "INSERT OR IGNORE INTO archive.entries
                     SELECT * FROM main.entries WHERE session_id IN (SELECT id FROM linked)"
                )
                .insert()
                .await?;
                Ok(())
            })
            .await;
        source.close().await;
        copied?;

        db::query!(
            self.0.catalog,
            "UPDATE sessions SET file = {archive}
             WHERE day = {day} AND (itinerary_id <> '' OR id IN (SELECT session_id FROM booking_links))"
        )
        .update()
        .await?;
        Ok(())
    }

    /// Copies every file that changed since its last copy into `directory`. The copies are whole
    /// even while the log is written. `keep_days` also deletes older days there; without it they
    /// stay.
    ///
    /// A finished day is therefore copied once. Bodies stay encrypted: a backup is worth nothing
    /// without its key.
    pub async fn backup(&self, directory: &Path, keep_days: Option<i64>) -> Result<BackupReport> {
        for directory in [directory.to_owned(), directory.join(DAYS), directory.join(ARCHIVE)] {
            tokio::fs::create_dir_all(directory).await?;
        }

        let mut report = BackupReport::default();
        for file in self.0.files.list().await? {
            let Some(changed) = last_change(&self.0.files.path(&file)).await? else {
                continue;
            };
            let copy = directory.join(&file);
            if last_change(&copy).await?.is_some_and(|copied| copied >= changed) {
                report.skipped += 1;
                continue;
            }
            report.bytes += self.copy(&file, &copy, changed).await?;
            report.copied.push(file);
        }

        if let Some(days) = keep_days {
            let first_kept = days_before(Timestamp::now(), days)?;
            for name in databases_in(&directory.join(DAYS)).await? {
                if name.parse::<Date>().is_ok_and(|day| day < first_kept) {
                    let file = format!("{DAYS}/{name}.sqlite");
                    tokio::fs::remove_file(directory.join(&file)).await?;
                    report.pruned.push(file);
                }
            }
        }
        Ok(report)
    }

    /// Writes one copy and dates it like its source. Answers its size.
    ///
    /// The date is how the next backup sees whether the source changed. The copy gets its name
    /// last, so one that was interrupted is never taken for a finished one.
    async fn copy(&self, file: &str, copy: &Path, changed: SystemTime) -> Result<u64> {
        let source = if file == CATALOG {
            self.0.catalog.clone()
        } else {
            self.0.files.open(file).await?
        };
        let unfinished = with_suffix(copy, ".tmp");
        remove_if_exists(&unfinished).await?;
        let target = unfinished.display().to_string();
        db::query!(source, "VACUUM INTO {target}").statement().await?;

        let written = tokio::fs::File::options().write(true).open(&unfinished).await?;
        written.into_std().await.set_modified(changed)?;
        tokio::fs::rename(&unfinished, copy).await?;
        Ok(tokio::fs::metadata(copy).await?.len())
    }
}

fn days_before(now: Timestamp, days: i64) -> Result<Date> {
    Ok(now.to_zoned_datetime(TimeZone::UTC).date().checked_sub(days.days())?)
}

/// When a database last changed, or `None` when it does not exist. Fresh changes are in its
/// write-ahead log, and the file itself still has its old date.
async fn last_change(path: &Path) -> Result<Option<SystemTime>> {
    let Some(file) = metadata(path).await? else {
        return Ok(None);
    };
    let log = metadata(&with_suffix(path, "-wal")).await?;
    let changed = file.modified()?;
    Ok(Some(match log.filter(|log| log.len() > 0) {
        Some(log) => changed.max(log.modified()?),
        None => changed,
    }))
}

async fn metadata(path: &Path) -> Result<Option<std::fs::Metadata>> {
    match tokio::fs::metadata(path).await {
        Ok(found) => Ok(Some(found)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

async fn remove_if_exists(path: &Path) -> Result<()> {
    match tokio::fs::remove_file(path).await {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut path = path.as_os_str().to_owned();
    path.push(suffix);
    path.into()
}
