//! The clients of the partner API.

use abeds_auth::internal::Operator;
use abeds_retail::{ClientAccount, RetailService};
use axum::Extension;
use laravel::prelude::*;
use serde::Serialize;

use crate::http::answers::{answer, id, ok};
use crate::http::operator::read;

#[derive(Serialize)]
struct Clients {
    total: usize,
    clients: Vec<ClientAccount>,
}

pub async fn index(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
) -> laravel::Result<Response> {
    let clients = service.desk(&operator).clients().await?;
    ok(&Clients {
        total: clients.len(),
        clients,
    })
}

pub async fn show(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Params(client): Params<String>,
) -> laravel::Result<Response> {
    let client_id = id("client_id", &client)?;
    ok(&service.desk(&operator).client(client_id).await?)
}

pub async fn store(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    request: Request,
) -> laravel::Result<Response> {
    let client = service.desk(&operator).create_client(read(&request)?).await?;
    answer(StatusCode::CREATED, &client)
}

pub async fn update(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Params(client): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let client_id = id("client_id", &client)?;
    let form = read(&request)?;
    ok(&service.desk(&operator).update_client(client_id, form).await?)
}
