//! The hotel has said yes to a booking on request, and told it to an operator.

use abeds_booking::BookingService;
use laravel::prelude::*;
use serde::Serialize;

use crate::http::answers::{ok, refused};

#[derive(Serialize)]
struct Confirmed<'a> {
    success: bool,
    itinerary_id: &'a str,
    status: String,
}

pub async fn update(
    bookings: Inject<BookingService>,
    Params(itinerary_id): Params<String>,
) -> laravel::Result<Response> {
    let itinerary_id = itinerary_id.trim();
    let status = bookings.confirm(itinerary_id).await.map_err(refused)?;
    ok(&Confirmed {
        success: true,
        itinerary_id,
        status,
    })
}
