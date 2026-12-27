//! One card of a payment.

use std::sync::Arc;

use abeds_foundation::error::ApiError;
use abeds_retail::RetailService;
use laravel::prelude::*;

use crate::http::retail::{Agent, ok, read, refused};

pub async fn show(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params((payment, seq)): Params<(String, String)>,
) -> laravel::Result<Response> {
    ok(&service.card(&who, &payment, place(&seq)?).await?)
}

/// Holds the money on the card that the browser has a token for.
pub async fn update(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params((payment, seq)): Params<(String, String)>,
    request: Request,
) -> laravel::Result<Response> {
    let seq = place(&seq)?;
    let service: Arc<RetailService> = service.into();
    ok(&service.authorise_card(&who, &payment, seq, read(&request)?).await?)
}

/// Which card of the payment is meant. The first is 1, and there are never more than four.
fn place(seq: &str) -> laravel::Result<i64> {
    let seq = seq.parse().ok().filter(|seq| (1..=4).contains(seq));
    seq.ok_or_else(|| refused(ApiError::not_found("no such card in this payment")))
}
