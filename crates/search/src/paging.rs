//! How lists are paged: the same limits everywhere.

use crate::request::MAX_OFFSET;
use abeds_foundation::error::ApiError;

const DEFAULT_LIMIT: i64 = 50;
const MAX_LIMIT: i64 = 250;

/// The page size for what a caller asked for. Too much becomes the most there is, and nothing or
/// less the default.
#[must_use]
pub fn limit(wanted: i64) -> i64 {
    if wanted <= 0 {
        DEFAULT_LIMIT
    } else {
        wanted.min(MAX_LIMIT)
    }
}

/// How many entries to skip. A negative number counts as none.
///
/// Too many are refused and not cut down: a client that pages on would get the same page for ever and
/// never learn why. The database has to read everything it skips, which takes minutes far behind in a
/// large table. `instead` says what the client can do, unless it is empty.
pub fn offset(wanted: i64, instead: &str) -> Result<i64, ApiError> {
    if wanted > MAX_OFFSET {
        let separator = if instead.is_empty() { "" } else { "; " };
        let message = format!("offset must not exceed {MAX_OFFSET}{separator}{instead}");
        return Err(ApiError::invalid(message).with_field("offset"));
    }
    Ok(wanted.max(0))
}
