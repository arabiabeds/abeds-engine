//! The bookings our accounting makes invoices for.

use abeds_auth::internal::Operator;
use abeds_retail::{INVOICE_DUE_AFTER, InvoicedBooking, RetailService};
use axum::Extension;
use laravel::prelude::*;
use serde::Serialize;

use crate::http::answers::ok;
use crate::http::handlers::retail::Page;

#[laravel::query]
pub struct Wanted {
    /// `all`, or anything else for those that wait for their invoice.
    #[default]
    filter: String,
    #[default]
    q: String,
}

#[derive(Serialize)]
struct ToInvoice {
    total: u64,
    due_after_days: i64,
    bookings: Vec<InvoicedBooking>,
}

pub async fn index(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Query(wanted): Query<Wanted>,
    Query(page): Query<Page>,
) -> laravel::Result<Response> {
    let only_due = wanted.filter != "all";
    let desk = service.desk(&operator);
    let bookings = desk.bookings_to_invoice(only_due, &wanted.q, page.limit, page.offset);
    let (total, bookings) = bookings.await?;
    ok(&ToInvoice {
        total,
        due_after_days: INVOICE_DUE_AFTER,
        bookings,
    })
}
