//! Adopting a database the Go service built.
//!
//! The framework loads the baseline schema into any database that has no recorded migration. A live
//! database therefore gets the baseline recorded first, without running it.
//!
//! ```text
//! create own_portal.migrations  ->  already recorded? done
//!                               ->  compare the Go ledger with the baseline's  ->  record
//! ```

use laravel::Result;
use laravel::db::{self, Transaction};
use sha2::{Digest as _, Sha256};

/// The one row that stands for every Go migration up to and including the baseline.
pub const NAME: &str = "0000_00_00_000000_own_portal_baseline";

/// What the baseline stands for: SHA-256 over the Go ledger's `file checksum` lines, by file name.
const GO_LEDGER: &str = include_str!("../database/schema/go-ledger.sha256");

/// Record the baseline in `own_portal.migrations`, if the database is exactly at the baseline.
///
/// Returns `false` when it was already recorded. Any difference in the Go ledger, one migration
/// more included, is an error: the schema would not be the one later migrations are written for.
pub async fn adopt(tx: &mut Transaction<'_>) -> Result<bool> {
    // The framework finds the table by its bare name, so another project's `public.migrations`
    // would answer for ours if ours did not exist. It also takes no lock: UNIQUE makes the slower
    // of two simultaneous deploys roll back instead of running a data migration twice.
    db::query!(
        tx,
        "CREATE TABLE IF NOT EXISTS own_portal.migrations (
             id serial PRIMARY KEY, migration varchar(255) NOT NULL UNIQUE, batch integer NOT NULL)"
    )
    .statement()
    .await?;

    let recorded = db::query!(
        tx,
        "SELECT count(*) FROM own_portal.migrations WHERE migration = {NAME}"
    )
    .scalar::<i64>()
    .await?;
    if recorded > Some(0) {
        return Ok(false);
    }

    let ledger = db::query!(
        tx,
        "SELECT coalesce(string_agg(file || ' ' || checksum, E'\\n' ORDER BY file COLLATE \"C\"), '')
         FROM own_portal.schema_migrations"
    )
    .scalar::<String>()
    .await?
    .unwrap_or_default();
    let found = hex(&Sha256::digest(ledger));
    if found != GO_LEDGER.trim() {
        return Err(laravel::Error::msg(
            "the database is not at the baseline: its Go migration ledger differs from the one the baseline was made from",
        ));
    }

    db::query!(
        tx,
        "INSERT INTO own_portal.migrations (migration, batch) VALUES ({NAME}, 1)"
    )
    .insert()
    .await?;
    Ok(true)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
