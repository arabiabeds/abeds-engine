//! Moving a booking to another stay.

use std::sync::Arc;

use abeds_retail::RetailService;
use laravel::prelude::*;

use crate::http::retail::{Agent, answer, id, read};
use crate::http::sessions::Session;

pub async fn store(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(booking): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Session(recorder) = Session::of(&request);
    let booking_id = id("booking_id", &booking)?;
    let service: Arc<RetailService> = service.into();
    let changed = service.change(&who, recorder, booking_id, read(&request)?).await?;
    answer(StatusCode::CREATED, &changed)
}
