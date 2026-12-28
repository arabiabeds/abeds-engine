//! What help there is.

use abeds_retail::{HOURLY_LIMIT, RetailService};
use laravel::prelude::*;
use serde::Serialize;

use crate::http::retail::ok;

#[derive(Serialize)]
struct Config {
    /// Without one the page shows only the tickets.
    assistant: bool,
    hourly_limit: i64,
}

pub async fn show(service: Inject<RetailService>) -> laravel::Result<Response> {
    ok(&Config {
        assistant: service.has_assistant(),
        hourly_limit: HOURLY_LIMIT,
    })
}
