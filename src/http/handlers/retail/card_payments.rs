//! A payment by card, before anything is booked with it.

use std::sync::Arc;

use abeds_retail::RetailService;
use laravel::prelude::*;

use crate::http::retail::{Agent, answer, done, read};

/// Opens a payment for a quote.
pub async fn store(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    request: Request,
) -> laravel::Result<Response> {
    let payment = service.open_payment(&who, read(&request)?).await?;
    answer(StatusCode::CREATED, &payment)
}

/// Ends a payment and gives its cards free.
pub async fn destroy(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(payment): Params<String>,
) -> laravel::Result<Response> {
    let service: Arc<RetailService> = service.into();
    service.abort_payment(&who, &payment).await?;
    done()
}
