//! The database connection: its size, and what every session of it starts with.
//!
//! The database is shared with the Go service and other projects, so the limits are the Go
//! service's. Behind PgBouncer they belong on the database role instead: see `crates/db/README.md`.

use laravel::config::database::{ConnectionConfig, Database};
use laravel::config::{self, Config, Env};
use laravel::db::{AssertSqlSafe, SqlSafeStr as _};
use laravel::prelude::*;

const NAME: &str = "postgres";

#[config::section]
fn database(env: &Env) -> Database {
    let mut database = Database::from_env(env);

    // Only a starting point: `DATABASE_URL` and the other variables of the default connection
    // replace what they name.
    let connection = ConnectionConfig::new("postgres://postgres@127.0.0.1/laravel")
        .max_connections(25)
        .idle_timeout(5.minutes())
        // By this name the sessions can be told from the Go service's, which are called `abeds`.
        .initialize("SET application_name = 'abeds-engine'")
        // Without it the framework would find the `migrations` table of another project.
        .initialize("SET search_path = own_portal, public")
        // Compiling the large selections takes longer than running them.
        .initialize("SET jit = off")
        // Enough for every command, and still an end for one that got lost.
        .initialize("SET statement_timeout = '1h'")
        // When a client gives up, the framework only closes the connection. Without this the database would work on for
        // nobody, while the client asks again: a slow minute would pile up statements beyond the limit above.
        .initialize("SET client_connection_check_interval = '1s'");
    database.add_connection(NAME, connection).apply_env(env);

    database
}

/// Lets a statement run for 15 seconds only, unless `DB_STATEMENT_TIMEOUT_MS` says otherwise. This
/// is for the server: one slow request must not hold its connection while others wait for one.
pub fn limit_statements(config: &mut Config, env: &Env) {
    let milliseconds = env.get::<u32>("DB_STATEMENT_TIMEOUT_MS").unwrap_or(15_000);
    if let Some(connection) = config.database.connections.get_mut(NAME) {
        let limit = AssertSqlSafe(format!("SET statement_timeout = {milliseconds}"));
        connection.init_sql.push(limit.into_sql_str());
    }
}
