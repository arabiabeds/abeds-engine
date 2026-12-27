//! An operator found out what became of a room, and an agency that had booked it is refunded. Both belong together, also
//! when the operator closes the page after the first.

use std::sync::Arc;

use abeds_auth::internal::Operator;
use abeds_booking::back_office::RoomVerdict;
use abeds_booking::{BookingService, to_the_end};
use abeds_db::operator_actions::{Action, OperatorAction};
use abeds_db::room_settlements::Attempt;
use abeds_retail::{RetailService, Settlement};
use axum::Extension;
use laravel::prelude::*;
use serde::Serialize;
use serde_json::json;

use super::organization;
use crate::http::answers::{id, ok, refused};
use crate::http::operator::read;
use crate::http::sessions::Session;

#[derive(Serialize)]
struct Settled<'a> {
    success: bool,
    itinerary_id: &'a str,
    room_cancellation: Attempt,
    booking_cancelled: bool,
    /// Another room of the same request is still open.
    claim_kept: bool,
    active_room_count: i64,
    /// Only for the booking of an agency.
    #[serde(skip_serializing_if = "Option::is_none")]
    retail_settlement: Option<&'static str>,
}

pub async fn store(
    bookings: Inject<BookingService>,
    retail: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Params((itinerary_id, attempt)): Params<(String, String)>,
    request: Request,
) -> laravel::Result<Response> {
    let id = id("id", &attempt)?;
    let verdict: RoomVerdict = read(&request)?;
    let session = Session::of(&request);
    session.summarize([("room_cancellation_id", json!(id))]).await;
    let itinerary_id = itinerary_id.trim();
    let mut action = OperatorAction {
        action: Action::SettleRoom,
        itinerary_id: itinerary_id.to_owned(),
        operator: operator.name.clone(),
        rooms: Vec::new(),
    };
    let (bookings, retail): (Arc<BookingService>, Arc<RetailService>) = (bookings.into(), retail.into());
    let work = async move {
        let organization_id = organization(&operator);
        let settled = bookings.settle_room(organization_id, &action.itinerary_id, id, &verdict, &operator.name);
        let settled = settled.await?;
        let about = [
            ("outcome", json!(verdict.outcome)),
            ("room_index", json!(settled.attempt.room_index)),
        ];
        session.summarize(about).await;
        // While the end was unknown, nothing was done about the agency's booking.
        action.rooms = vec![settled.attempt.room_index];
        Ok((settled, retail.follow_operator(action).await))
    };
    let (settled, refunded) = to_the_end(work).await.map_err(refused)?;
    ok(&Settled {
        success: true,
        itinerary_id,
        room_cancellation: settled.attempt,
        booking_cancelled: settled.is_booking_cancelled,
        claim_kept: settled.is_line_held,
        active_room_count: settled.active_rooms,
        retail_settlement: refunded.map(Settlement::as_str),
    })
}
