//! Giving a booking back, or some of its rooms.

use std::sync::Arc;

use abeds_booking::listed_rooms;
use abeds_retail::RetailService;
use laravel::prelude::*;
use url::form_urlencoded;

use crate::http::retail::{Agent, id, ok, read, refused};
use crate::http::sessions::Session;

/// What it would cost now. `room_indexes` names the rooms, as a list or several times.
pub async fn show(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(booking): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Session(recorder) = Session::of(&request);
    let booking_id = id("booking_id", &booking)?;
    let rooms = named_rooms(&request)?;
    ok(&service.cancel_terms(&who, recorder, booking_id, &rooms).await?)
}

pub(super) fn named_rooms(request: &Request) -> laravel::Result<Vec<i64>> {
    let query = request.uri().query().unwrap_or_default().as_bytes();
    let named: Vec<_> = form_urlencoded::parse(query)
        .filter(|(name, _)| name == "room_indexes")
        .map(|(_, rooms)| rooms)
        .collect();
    listed_rooms(named.iter().map(|rooms| &**rooms)).map_err(refused)
}

pub async fn store(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(booking): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Session(recorder) = Session::of(&request);
    let booking_id = id("booking_id", &booking)?;
    let service: Arc<RetailService> = service.into();
    ok(&service.cancel(&who, recorder, booking_id, read(&request)?).await?)
}
