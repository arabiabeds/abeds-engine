//! The session log of this server: opened from the configuration, kept small, flushed at the end.

use abeds_foundation::seal::Sealer;
use abeds_sessionlog::store::{Settings, Store};
use laravel::config::Section;
use laravel::container::singleton;
use laravel::db::DatabaseManager;
use laravel::prelude::*;

use crate::config::platform;

/// The session log, or `None` when it is turned off. A type of its own, because "turned off" has to
/// be a service too: whoever records asks for it either way.
pub struct SessionLog(pub Option<Store>);

/// Asking for the [`Sealer`] here means that a missing `SUPPLIER_CREDENTIALS_KEY` stops the start,
/// with the log turned off as well. Without the key the issued partner keys could not be read
/// either.
#[singleton]
async fn session_log(
    config: Section<platform::SessionLog>,
    databases: Inject<DatabaseManager>,
    sealer: Inject<Sealer>,
) -> laravel::Result<SessionLog> {
    let directory = config.directory.to_string_lossy();
    if matches!(directory.trim().to_ascii_lowercase().as_str(), "" | "off") {
        return Ok(SessionLog(None));
    }
    let settings = Settings {
        directory: directory.trim().into(),
        retention_days: config.retention_days,
        max_body: config.max_body,
    };
    let store = Store::open(databases.into(), Sealer::clone(&sealer), settings).await?;
    Ok(SessionLog(Some(store)))
}

/// Deletes the days past the retention period. Sessions with a booking move to the archive first.
pub async fn delete_old_days(log: Inject<SessionLog>) -> laravel::Result<()> {
    if let Some(log) = &log.0 {
        let report = log.maintain(laravel::now().into()).await?;
        if report.days_deleted > 0 {
            tracing::info!(?report, "old days of the session log deleted");
        }
    }
    Ok(())
}

/// Writes what is still queued. It runs last when the server stops.
pub async fn flush(log: Inject<SessionLog>) -> laravel::Result<()> {
    if let Some(log) = &log.0 {
        log.flush().await;
    }
    Ok(())
}
