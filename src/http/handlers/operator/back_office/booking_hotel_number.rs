//! The number under which the hotel knows a booking.

use abeds_booking::BookingService;
use abeds_foundation::json::whole_seconds;
use jiff::Timestamp;
use laravel::prelude::*;
use serde::Serialize;

use super::HotelNumber;
use crate::http::answers::{ok, refused};
use crate::http::operator::read;

#[derive(Serialize)]
struct Written<'a> {
    success: bool,
    itinerary_id: &'a str,
    hcn: String,
    #[serde(serialize_with = "whole_seconds")]
    updated_at: Timestamp,
}

pub async fn update(
    bookings: Inject<BookingService>,
    Params(itinerary_id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let form: HotelNumber = read(&request)?;
    let itinerary_id = itinerary_id.trim();
    let hcn = bookings.write_hotel_number(itinerary_id, &form.hcn).await;
    ok(&Written {
        success: true,
        itinerary_id,
        hcn: hcn.map_err(refused)?,
        updated_at: Timestamp::now(),
    })
}
