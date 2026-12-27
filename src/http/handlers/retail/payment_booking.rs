//! The booking that a card payment is for.

use std::sync::Arc;

use abeds_retail::RetailService;
use laravel::prelude::*;

use crate::http::retail::{Agent, answer};
use crate::http::sessions::Session;

/// Books, and charges the cards.
pub async fn store(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(payment): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Session(recorder) = Session::of(&request);
    let service: Arc<RetailService> = service.into();
    let booking = service.complete_payment(&who, recorder, &payment).await?;
    answer(StatusCode::CREATED, &booking)
}
