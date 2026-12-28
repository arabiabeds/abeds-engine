//! An agency is refunded for what is cancelled at the platform, after that did not work the first time.

use abeds_auth::internal::Operator;
use abeds_retail::RetailService;
use axum::Extension;
use laravel::prelude::*;
use serde::Serialize;

use crate::http::answers::ok;

#[derive(Serialize)]
struct Settled<'a> {
    itinerary_id: &'a str,
    /// `settled`, `pending` or `review`.
    retail_settlement: &'static str,
}

pub async fn store(
    retail: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Params(itinerary_id): Params<String>,
) -> laravel::Result<Response> {
    let retail = retail.into();
    let settlement = RetailService::retry_settlement(&retail, &itinerary_id, &operator.name).await?;
    ok(&Settled {
        itinerary_id: &itinerary_id,
        retail_settlement: settlement.as_str(),
    })
}
