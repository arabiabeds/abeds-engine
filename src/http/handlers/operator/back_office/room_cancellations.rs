//! Every attempt to cancel a single room, and those that somebody has to look after.

use abeds_auth::internal::Operator;
use abeds_booking::BookingService;
use abeds_db::room_settlements::{ABANDONED_AFTER, Attempt};
use axum::Extension;
use laravel::prelude::*;
use serde::Serialize;

use super::{MOST, Wanted, organization};
use crate::http::answers::{ok, refused};

#[derive(Serialize)]
struct Attempts {
    total: i64,
    limit: i64,
    offset: i64,
    stale_after_seconds: i64,
    room_cancellations: Vec<Attempt>,
}

pub async fn index(
    bookings: Inject<BookingService>,
    Extension(operator): Extension<Operator>,
    Query(wanted): Query<Wanted>,
) -> laravel::Result<Response> {
    let (offset, limit) = (wanted.offset(), wanted.limit(MOST));
    let attempts = bookings.room_attempts(organization(&operator), wanted.status(), offset, limit);
    let attempts = attempts.await.map_err(refused)?;
    ok(&Attempts {
        total: attempts.total,
        limit,
        offset,
        stale_after_seconds: ABANDONED_AFTER,
        room_cancellations: attempts.rows,
    })
}
