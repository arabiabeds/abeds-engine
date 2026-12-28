//! Giving back a booking of the agency's API client, or some of its rooms.
//!
//! Whether the user may do that is settled before the request is read. A mistake in it must not tell anybody that there
//! is such a booking.

use abeds_auth::retail::Permission;
use abeds_retail::RetailService;
use laravel::prelude::*;

use super::booking_cancellation::named_rooms;
use crate::http::retail::{Agent, ok, read};
use crate::http::sessions::Session;

/// What it would cost now. `room_indexes` names the rooms, as a list or several times.
pub async fn show(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(itinerary_id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Session(recorder) = Session::of(&request);
    let access = service.api_access(&who, &itinerary_id, Permission::Cancel).await?;
    let rooms = named_rooms(&request)?;
    let terms = service.api_cancel_terms(&who, recorder, &access, &itinerary_id, &rooms);
    ok(&terms.await?)
}

pub async fn store(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(itinerary_id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Session(recorder) = Session::of(&request);
    let access = service.api_access(&who, &itinerary_id, Permission::Cancel).await?;
    let cancelled = service.api_cancel(&who, recorder, &access, &itinerary_id, read(&request)?);
    ok(&cancelled.await?)
}
