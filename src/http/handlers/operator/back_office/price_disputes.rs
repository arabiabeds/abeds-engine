//! Bookings that a supplier confirmed for more than we booked them at.

use abeds_booking::BookingService;
use abeds_db::price_disputes::PriceDispute;
use laravel::prelude::*;
use serde::Serialize;

use super::{MOST, Wanted};
use crate::http::answers::{ok, refused};

#[derive(Serialize)]
struct Disputes {
    total: i64,
    limit: i64,
    offset: i64,
    disputes: Vec<PriceDispute>,
}

pub async fn index(bookings: Inject<BookingService>, Query(wanted): Query<Wanted>) -> laravel::Result<Response> {
    let (offset, limit) = (wanted.offset(), wanted.limit(MOST));
    let disputes = bookings.price_disputes(wanted.status(), offset, limit).await;
    let disputes = disputes.map_err(refused)?;
    ok(&Disputes {
        total: disputes.total,
        limit,
        offset,
        disputes: disputes.rows,
    })
}
