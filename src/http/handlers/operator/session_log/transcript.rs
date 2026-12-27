//! A whole session as one text file, for whoever reads it outside the portal or sends it to a supplier.

use std::collections::BTreeSet;

use abeds_foundation::error::ApiError;
use laravel::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE};
use laravel::prelude::*;

use super::{reach, store};
use crate::http::answers::refused;
use crate::services::session_log::SessionLog;

#[laravel::query]
pub struct Wanted {
    /// The numbers of the entries to write, with commas between them. All of them when it is empty.
    #[default]
    entries: String,
}

pub async fn show(
    log: Inject<SessionLog>,
    Params(session): Params<String>,
    Query(wanted): Query<Wanted>,
) -> laravel::Result<Response> {
    let store = store(&log)?;
    let only = wanted.numbers()?;
    let session = reach(store, &session).await?;
    let text = store.transcript(&session, &only).await?;

    let mut name = session.id;
    if !only.is_empty() {
        let numbers: Vec<String> = only.iter().map(i64::to_string).collect();
        name = format!("{name}-entries-{}", numbers.join("-"));
    }
    let headers = [
        (CONTENT_TYPE, "text/plain; charset=utf-8".to_owned()),
        (CONTENT_DISPOSITION, format!("attachment; filename=\"{name}.txt\"")),
        (CACHE_CONTROL, "no-store".to_owned()),
    ];
    Ok((headers, text).into_response())
}

impl Wanted {
    fn numbers(&self) -> laravel::Result<BTreeSet<i64>> {
        if self.entries.trim().is_empty() {
            return Ok(BTreeSet::new());
        }
        let numbers = self.entries.split(',').map(|number| number.trim().parse().ok());
        let numbers: Option<BTreeSet<i64>> = numbers.map(|number| number.filter(|number| *number > 0)).collect();
        numbers.ok_or_else(|| {
            let message = "must be a comma-separated list of positive sequence numbers";
            refused(ApiError::invalid(message).with_field("entries"))
        })
    }
}
