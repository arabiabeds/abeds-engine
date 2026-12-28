//! The e-mails about a booking.

use abeds_retail::RetailService;
use laravel::prelude::*;
use serde_json::json;

use crate::http::retail::{Agent, answer, id};

pub async fn index(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(booking): Params<String>,
) -> laravel::Result<Response> {
    let notifications = service.letters_of(&who, id("booking_id", &booking)?).await?;
    answer(StatusCode::OK, &json!({"notifications": notifications}))
}
