//! The agencies a client could be linked to.

use abeds_auth::internal::Operator;
use abeds_retail::RetailService;
use axum::Extension;
use laravel::prelude::*;

use crate::http::answers::{id, ok};

pub async fn index(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Params(client): Params<String>,
) -> laravel::Result<Response> {
    let client_id = id("client_id", &client)?;
    ok(&service.desk(&operator).link_candidates(client_id).await?)
}
