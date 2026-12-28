//! What is done with the session log from outside the server, which may be writing to it meanwhile.

use std::path::PathBuf;

use abeds_sessionlog::Store;
use laravel::Error;
use laravel::console::{Console, command};
use laravel::container::Inject;

use crate::services::session_log::SessionLog;

/// Copy what has changed in the session log since its last copy.
///
/// What was said to suppliers stays encrypted, so a copy can only be read with SUPPLIER_CREDENTIALS_KEY.
#[command("session-log:backup")]
pub async fn back_up_session_log(
    /// Where the copies are.
    directory: PathBuf,
    /// Delete the copies of days that are older than this. Without it all of them stay.
    #[arg(long, value_name = "DAYS", value_parser = clap::value_parser!(i64).range(1..))]
    keep_days: Option<i64>,
    log: Inject<SessionLog>,
    console: &mut Console,
) -> laravel::Result<()> {
    let report = store(&log)?.backup(&directory, keep_days).await?;
    console.line(serde_json::to_string_pretty(&report)?);
    Ok(())
}

/// Delete the days of the session log that are past their time, as the server does every day.
///
/// Sessions that led to a booking move to the archive first.
#[command("session-log:prune")]
pub async fn prune_session_log(log: Inject<SessionLog>, console: &mut Console) -> laravel::Result<u8> {
    let report = store(&log)?.maintain(laravel::now().into()).await?;
    console.line(serde_json::to_string_pretty(&report)?);
    Ok(u8::from(!report.failures.is_empty()))
}

fn store(log: &SessionLog) -> laravel::Result<&Store> {
    log.0
        .as_ref()
        .ok_or_else(|| Error::msg("there is no session log here, because SESSION_LOG_DIR is off"))
}
