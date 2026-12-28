//! With which suppliers a booking is.

use abeds_booking::BookingService;
use abeds_db::booking_lines::BookingLine;
use laravel::prelude::*;
use serde::Serialize;

use crate::http::answers::{answer, id, ok, refused};
use crate::http::operator::read;

#[derive(Serialize)]
struct Added {
    success: bool,
    line: BookingLine,
}

#[derive(Serialize)]
struct Cancelled {
    success: bool,
    message: &'static str,
}

pub async fn store(
    bookings: Inject<BookingService>,
    Params(itinerary_id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let form = read(&request)?;
    let added = bookings.add_line(&itinerary_id, &form).await.map_err(refused)?;
    let line = added.line;
    answer(StatusCode::CREATED, &Added { success: true, line })
}

pub async fn destroy(
    bookings: Inject<BookingService>,
    Params((itinerary_id, line)): Params<(String, String)>,
) -> laravel::Result<Response> {
    let line_id = id("line_id", &line)?;
    bookings.drop_line(&itinerary_id, line_id).await.map_err(refused)?;
    ok(&Cancelled {
        success: true,
        message: "Line cancelled",
    })
}
