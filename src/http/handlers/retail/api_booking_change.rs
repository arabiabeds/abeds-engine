//! Moving a booking of the agency's API client to a stay that is booked on the site.

use std::sync::Arc;

use abeds_auth::retail::Permission;
use abeds_retail::RetailService;
use laravel::prelude::*;

use crate::http::retail::{Agent, answer, read};
use crate::http::sessions::Session;

pub async fn store(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(itinerary_id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Session(recorder) = Session::of(&request);
    let access = service.api_access(&who, &itinerary_id, Permission::Modify).await?;
    let service: Arc<RetailService> = service.into();
    let changed = service.api_change(&who, recorder, access, &itinerary_id, read(&request)?);
    answer(StatusCode::CREATED, &changed.await?)
}
