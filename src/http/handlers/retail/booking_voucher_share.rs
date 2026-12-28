//! Sending the voucher of a booking to the guest by e-mail.

use abeds_retail::RetailService;
use laravel::prelude::*;
use serde_json::json;

use crate::http::retail::{Agent, answer, id, read};

/// The answer comes before the e-mail is sent. What became of it is among the notifications of the booking.
pub async fn store(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(booking): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let id = id("booking_id", &booking)?;
    service.share_voucher(&who, id, read(&request)?).await?;
    answer(StatusCode::ACCEPTED, &json!({"queued": true}))
}
