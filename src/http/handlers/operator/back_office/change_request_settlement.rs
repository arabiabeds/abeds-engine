//! What a supplier answered to a wish.

use abeds_auth::internal::Operator;
use abeds_booking::BookingService;
use axum::Extension;
use laravel::prelude::*;
use serde::Deserialize;

use super::change_requests::Done;
use crate::http::answers::{ok, refused};
use crate::http::operator::read;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Settlement {
    status: String,
    /// The client reads it.
    note: String,
}

pub async fn store(
    bookings: Inject<BookingService>,
    Extension(operator): Extension<Operator>,
    Params(id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Settlement { status, note } = read(&request)?;
    let settled = bookings.settle_request(id.trim(), status.trim(), &note, &operator.name);
    let change_request = settled.await.map_err(refused)?;
    ok(&Done {
        success: true,
        change_request,
    })
}
