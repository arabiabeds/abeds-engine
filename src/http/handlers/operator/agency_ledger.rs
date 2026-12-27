//! What an agency owes, and what root agencies paid us.

use abeds_auth::internal::Operator;
use abeds_db::credit::AgencyCredit;
use abeds_db::retail_ledger::Entry;
use abeds_retail::RetailService;
use axum::Extension;
use laravel::prelude::*;
use serde::Serialize;

use crate::http::answers::{answer, id, ok};
use crate::http::handlers::retail::Page;
use crate::http::operator::read;

#[derive(Serialize)]
struct Ledger {
    credit: AgencyCredit,
    total: i64,
    entries: Vec<Entry>,
}

pub async fn index(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Params(agency): Params<String>,
    Query(page): Query<Page>,
) -> laravel::Result<Response> {
    let agency_id = id("agency_id", &agency)?;
    let desk = service.desk(&operator);
    let (total, entries, credit) = desk.ledger(agency_id, page.limit, page.offset).await?;
    ok(&Ledger { credit, total, entries })
}

/// Notes a payment. Every other row comes from a booking.
pub async fn store(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Params(agency): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let agency_id = id("agency_id", &agency)?;
    let payment = read(&request)?;
    let entry = service.desk(&operator).record_payment(agency_id, payment).await?;
    answer(StatusCode::CREATED, &entry)
}
