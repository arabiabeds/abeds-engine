//! The connections of this service to the database, as the database sees them. The framework does not tell how many of its
//! pool are in use.

use laravel::Result;
use laravel::db;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, db::FromRow)]
pub struct Connections {
    /// Those that a request is working with, or whose transaction is open.
    pub acquired: i64,
    pub idle: i64,
}

/// Counts them by the name that every connection of this service gives itself, so a second copy of the service counts too.
pub async fn count() -> Result<Connections> {
    let counts = db::query!(
        "SELECT count(*) FILTER (WHERE state <> 'idle') AS acquired, count(*) FILTER (WHERE state = 'idle') AS idle
         FROM pg_stat_activity
         WHERE application_name = current_setting('application_name') AND datname = current_database()
             AND usename = current_user"
    );
    Ok(counts.select_one_as().await?.unwrap_or_default())
}
