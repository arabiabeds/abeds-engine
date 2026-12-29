//! Whether a key of the partner API works.

use abeds_auth::internal::Operator;
use abeds_retail::RetailService;
use axum::Extension;
use laravel::prelude::*;

use crate::http::answers::ok;

/// Enables a key again.
pub async fn store(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Params(api_key): Params<String>,
) -> laravel::Result<Response> {
    let desk = service.desk(&operator);
    ok(&desk.set_partner_key_active(&api_key, true).await?)
}

/// Disables a key. Everything that is booked under it stays.
pub async fn destroy(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Params(api_key): Params<String>,
) -> laravel::Result<Response> {
    let desk = service.desk(&operator);
    ok(&desk.set_partner_key_active(&api_key, false).await?)
}
