//! Another secret for a key of the partner API.

use abeds_auth::internal::Operator;
use abeds_retail::RetailService;
use axum::Extension;
use laravel::prelude::*;
use serde::Deserialize;

use super::partner_keys::with_secret;
use crate::http::operator::read;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Form {
    old_secret_ends: String,
}

pub async fn store(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Params(api_key): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let form: Form = read(&request)?;
    let desk = service.desk(&operator);
    let made = desk.replace_partner_secret(&api_key, &form.old_secret_ends).await?;
    with_secret(StatusCode::OK, made)
}
