//! What an agency owes the one above it, and the payments it made.

use abeds_db::retail_ledger::Entry;
use abeds_retail::RetailService;
use laravel::prelude::*;
use serde::Serialize;

use super::Page;
use crate::http::retail::{Agent, answer, id, ok, read};

#[derive(Serialize)]
struct Ledger {
    total: i64,
    entries: Vec<Entry>,
}

pub async fn index(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(agency): Params<String>,
    Query(page): Query<Page>,
) -> laravel::Result<Response> {
    let agency_id = id("agency_id", &agency)?;
    let (total, entries) = service.ledger(&who, agency_id, page.limit, page.offset).await?;
    ok(&Ledger { total, entries })
}

/// Notes a payment. Every other row comes from a booking.
pub async fn store(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(agency): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let agency_id = id("agency_id", &agency)?;
    let entry = service.record_payment(&who, agency_id, read(&request)?).await?;
    answer(StatusCode::CREATED, &entry)
}
