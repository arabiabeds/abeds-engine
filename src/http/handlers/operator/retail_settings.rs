//! How the retail site sells, for every agency.

use abeds_auth::internal::Operator;
use abeds_retail::RetailService;
use axum::Extension;
use laravel::prelude::*;

use crate::http::answers::ok;
use crate::http::operator::read;

pub async fn show(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
) -> laravel::Result<Response> {
    ok(&service.desk(&operator).settings().await?)
}

pub async fn update(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    request: Request,
) -> laravel::Result<Response> {
    let change = read(&request)?;
    ok(&service.desk(&operator).update_settings(&change).await?)
}
