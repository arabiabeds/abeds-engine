//! The e-mails that bring an offer to customers.

use abeds_retail::RetailService;
use laravel::prelude::*;
use serde_json::json;

use crate::http::retail::{Agent, answer, id, ok, read};

pub async fn index(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(offer): Params<String>,
) -> laravel::Result<Response> {
    let notifications = service.letters_with_offer(&who, id("offer_id", &offer)?).await?;
    ok(&json!({"notifications": notifications}))
}

/// The answer comes before the e-mail is sent. What became of it is in the list above.
pub async fn store(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(offer): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let id = id("offer_id", &offer)?;
    service.send_offer(&who, id, read(&request)?).await?;
    answer(StatusCode::ACCEPTED, &json!({"queued": true}))
}
