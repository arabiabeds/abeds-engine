//! What was done to a key of the partner API.

use abeds_auth::internal::Operator;
use abeds_db::partner_keys::Event;
use abeds_retail::RetailService;
use axum::Extension;
use laravel::prelude::*;
use serde::Serialize;

use crate::http::answers::ok;

#[derive(Serialize)]
struct Events {
    total: usize,
    events: Vec<Event>,
}

pub async fn index(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Params(api_key): Params<String>,
) -> laravel::Result<Response> {
    let events = service.desk(&operator).partner_key_events(&api_key).await?;
    ok(&Events {
        total: events.len(),
        events,
    })
}
