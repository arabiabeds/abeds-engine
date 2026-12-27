//! What the hotel is asked for about a booking of the agency's API client, such as another name of the guest.

use abeds_auth::retail::Permission;
use abeds_booking::NewChangeRequest;
use abeds_retail::RetailService;
use laravel::prelude::*;

use crate::http::retail::{Agent, answer, ok, read};
use crate::http::sessions::Session;

pub async fn index(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(itinerary_id): Params<String>,
) -> laravel::Result<Response> {
    let access = service.api_access(&who, &itinerary_id, Permission::ViewAllBookings);
    ok(&service.api_change_requests(&access.await?, &itinerary_id).await?)
}

pub async fn store(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(itinerary_id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Session(recorder) = Session::of(&request);
    let access = service.api_access(&who, &itinerary_id, Permission::Modify).await?;
    let wanted: NewChangeRequest = read(&request)?;
    let requested = service.api_request_change(&who, recorder, &access, &itinerary_id, &wanted);
    answer(StatusCode::ACCEPTED, &requested.await?)
}
