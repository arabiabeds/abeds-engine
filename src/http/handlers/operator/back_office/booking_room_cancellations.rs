//! The attempts to cancel single rooms of one booking.

use abeds_auth::internal::Operator;
use abeds_booking::BookingService;
use abeds_db::room_settlements::{ABANDONED_AFTER, Attempt};
use axum::Extension;
use laravel::prelude::*;
use serde::Serialize;

use super::organization;
use crate::http::answers::{ok, refused};

#[derive(Serialize)]
struct Attempts<'a> {
    itinerary_id: &'a str,
    stale_after_seconds: i64,
    room_cancellations: Vec<Attempt>,
}

pub async fn index(
    bookings: Inject<BookingService>,
    Extension(operator): Extension<Operator>,
    Params(itinerary_id): Params<String>,
) -> laravel::Result<Response> {
    let itinerary_id = itinerary_id.trim();
    let attempts = bookings.room_attempts_of(organization(&operator), itinerary_id).await;
    ok(&Attempts {
        itinerary_id,
        stale_after_seconds: ABANDONED_AFTER,
        room_cancellations: attempts.map_err(refused)?,
    })
}
