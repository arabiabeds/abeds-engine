//! Who a booking is for.

use abeds_retail::RetailService;
use laravel::prelude::*;

use crate::http::retail::{Agent, id, ok, read};
use crate::http::sessions::Session;

pub async fn update(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(booking): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Session(recorder) = Session::of(&request);
    let booking_id = id("booking_id", &booking)?;
    ok(&service
        .update_guest(&who, recorder, booking_id, read(&request)?)
        .await?)
}
