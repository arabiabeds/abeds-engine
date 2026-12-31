//! Whether a key of the partner API works.

use std::sync::Arc;

use abeds_auth::internal::Operator;
use abeds_db::to_the_end;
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
    set(service.into(), operator, api_key, true).await
}

/// Disables a key. Everything that is booked under it stays.
pub async fn destroy(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Params(api_key): Params<String>,
) -> laravel::Result<Response> {
    set(service.into(), operator, api_key, false).await
}

async fn set(
    service: Arc<RetailService>,
    operator: Operator,
    api_key: String,
    is_active: bool,
) -> laravel::Result<Response> {
    let work = async move {
        service
            .desk(&operator)
            .set_partner_key_active(&api_key, is_active)
            .await
    };
    ok(&to_the_end(work).await??)
}
