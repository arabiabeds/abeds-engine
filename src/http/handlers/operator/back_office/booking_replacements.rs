//! A line of a booking moves to another supplier.

use abeds_booking::BookingService;
use abeds_db::booking_lines::BookingLine;
use laravel::prelude::*;
use serde::Serialize;

use crate::http::answers::{ok, refused};
use crate::http::operator::read;

#[derive(Serialize)]
struct Replaced {
    success: bool,
    line: BookingLine,
    message: String,
}

pub async fn store(
    bookings: Inject<BookingService>,
    Params(itinerary_id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let form = read(&request)?;
    let line = bookings.replace_line(&itinerary_id, &form).await.map_err(refused)?.line;
    ok(&Replaced {
        success: true,
        message: format!("Line successfully rebooked to {}", line.supplier_code),
        line,
    })
}
