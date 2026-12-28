//! How a dispute with a supplier about its price ended.

use abeds_auth::internal::Operator;
use abeds_booking::BookingService;
use abeds_db::price_disputes::PriceDispute;
use axum::Extension;
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use crate::http::answers::{id, ok, refused};
use crate::http::operator::read;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Settlement {
    status: String,
    notes: String,
}

#[derive(Serialize)]
struct Settled {
    success: bool,
    dispute: PriceDispute,
}

pub async fn store(
    bookings: Inject<BookingService>,
    Extension(operator): Extension<Operator>,
    Params(dispute): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let id = id("id", &dispute)?;
    let Settlement { status, notes } = read(&request)?;
    let settled = bookings.settle_price_dispute(id, status.trim(), &notes, &operator.name);
    let dispute = settled.await.map_err(refused)?;
    ok(&Settled { success: true, dispute })
}
