//! The mapping workbench: which hotels, rooms and destinations of our suppliers are the same, and how far that has come.
//! What the answers hold and what may be decided is in the `mapping` crate.

pub mod audit;
pub mod bulk_acceptances;
pub mod decisions;
pub mod destination_proposals;
pub mod detachments;
pub mod import_commits;
pub mod import_rollbacks;
pub mod import_template;
pub mod imports;
pub mod proposals;
pub mod room_proposals;
pub mod room_runs;
pub mod runs;
pub mod statistics;

use abeds_foundation::error::ApiError;

use crate::http::answers::refused;

/// The most pairs on one page, and as many as there are on it when nobody asks for fewer.
const PAGE: i64 = 200;
/// The pairs that wait for an operator, which is what the pages show first.
const PENDING: &str = abeds_db::mapping_proposals::PENDING;

fn limit(wanted: i64, usual: i64, most: i64) -> u64 {
    let limit = if wanted <= 0 { usual } else { wanted.min(most) };
    limit.unsigned_abs()
}

fn offset(text: &str) -> laravel::Result<u64> {
    if text.is_empty() {
        return Ok(0);
    }
    let offset: Result<u32, _> = text.parse();
    offset
        .map(u64::from)
        .map_err(|_| invalid("offset", "offset must be a non-negative integer"))
}

fn or_pending(status: &str) -> &str {
    if status.is_empty() { PENDING } else { status }
}

fn invalid(field: &str, message: &str) -> laravel::Error {
    refused(ApiError::invalid(message).with_field(field))
}
