//! The number under which the hotel knows one line of a booking.

use abeds_booking::BookingService;
use laravel::prelude::*;
use serde::Serialize;

use super::HotelNumber;
use crate::http::answers::{id, ok, refused};
use crate::http::operator::read;

#[derive(Serialize)]
struct Written {
    success: bool,
    hcn: String,
}

pub async fn update(
    bookings: Inject<BookingService>,
    Params((itinerary_id, line)): Params<(String, String)>,
    request: Request,
) -> laravel::Result<Response> {
    let line_id = id("line_id", &line)?;
    let form: HotelNumber = read(&request)?;
    let hcn = bookings.write_line_number(&itinerary_id, line_id, &form.hcn).await;
    ok(&Written {
        success: true,
        hcn: hcn.map_err(refused)?,
    })
}
