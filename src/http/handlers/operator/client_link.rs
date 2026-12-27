//! The agency a client is linked to. There is at most one, so it needs no id.

use abeds_auth::internal::Operator;
use abeds_retail::RetailService;
use axum::Extension;
use laravel::prelude::*;

use crate::http::answers::{answer, id, ok};
use crate::http::operator::read;

pub async fn update(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Params(client): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let client_id = id("client_id", &client)?;
    let form = read(&request)?;
    let (is_new, client) = service.desk(&operator).link_client(client_id, form).await?;
    let status = if is_new { StatusCode::CREATED } else { StatusCode::OK };
    answer(status, &client)
}

pub async fn destroy(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Params(client): Params<String>,
) -> laravel::Result<Response> {
    let client_id = id("client_id", &client)?;
    ok(&service.desk(&operator).unlink_client(client_id).await?)
}
