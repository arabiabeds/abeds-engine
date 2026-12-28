//! Searching for hotels.
//!
//! The answer to a new search has the hotels of the fastest supplier. The rest is told to an open page (see
//! `search_events`) or fetched here, state by state.

use abeds_foundation::error::ApiError;
use abeds_retail::{Found, RetailService};
use laravel::prelude::*;
use serde::Serialize;

use crate::http::retail::{Agent, answer, ok, read, refused};
use crate::http::sessions::Session;

#[laravel::query]
pub struct Seen {
    /// The state the page has.
    #[default]
    after: String,
}

#[derive(Serialize)]
struct Pending<'a> {
    after: u32,
    pending: bool,
    search_id: &'a str,
}

pub async fn store(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    request: Request,
) -> laravel::Result<Response> {
    let Session(recorder) = Session::of(&request);
    found(service.start_search(&who, recorder, read(&request)?).await?)
}

/// Waits for a state after the one the page has.
pub async fn show(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(search): Params<String>,
    Query(seen): Query<Seen>,
) -> laravel::Result<Response> {
    let after = match &*seen.after {
        "" => 0,
        after => after.parse().map_err(|_| {
            let refusal = ApiError::invalid("after must be a whole number, 0 or more");
            refused(refusal.with_field("after"))
        })?,
    };
    found(service.search(&who, &search, after).await?)
}

fn found(found: Found) -> laravel::Result<Response> {
    match found {
        Found::Reading(reading) => ok(&reading.result()),
        Found::Nothing { search_id, after } => {
            let pending = Pending {
                after,
                pending: true,
                search_id: &search_id,
            };
            answer(StatusCode::ACCEPTED, &pending)
        }
    }
}
