//! A booking with everything we know of it: whose it is, its suppliers and what they cost us, and what our operators did.

use abeds_booking::BookingService;
use abeds_db::booking_lines::BookingLine;
use abeds_db::follow_ups::Confirming;
use abeds_db::operator_actions::{OnBehalf, Recorded};
use abeds_partner_api::v1::booking::Booking;
use laravel::prelude::*;
use serde::Serialize;

use crate::http::answers::{ok, refused};

#[derive(Serialize)]
struct Shown {
    booking: WholeBooking,
}

#[derive(Serialize)]
struct WholeBooking {
    #[serde(flatten)]
    booking: Booking,
    /// The key of the client. This is the only answer that has it.
    #[serde(skip_serializing_if = "Option::is_none")]
    client_id: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    lines: Vec<BookingLine>,
    #[serde(skip_serializing_if = "Option::is_none")]
    on_behalf: Option<OnBehalf>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    operator_actions: Vec<Recorded>,
    #[serde(skip_serializing_if = "Option::is_none")]
    create_follow_up: Option<Confirming>,
}

pub async fn show(bookings: Inject<BookingService>, Params(itinerary_id): Params<String>) -> laravel::Result<Response> {
    let file = bookings.file(&itinerary_id).await.map_err(refused)?;
    ok(&Shown {
        booking: WholeBooking {
            client_id: file.booking.client_id.clone(),
            booking: file.booking.into(),
            lines: file.lines,
            on_behalf: file.on_behalf,
            operator_actions: file.actions,
            create_follow_up: file.follow_up,
        },
    })
}
