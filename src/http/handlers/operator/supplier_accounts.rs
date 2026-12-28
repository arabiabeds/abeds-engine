//! The logins at a supplier.

use abeds_auth::internal::Operator;
use abeds_registry::Registry;
use axum::Extension;
use laravel::prelude::*;

use crate::http::answers::{answer, id, ok};
use crate::http::operator::read;

pub async fn index(
    registry: Inject<Registry>,
    Extension(operator): Extension<Operator>,
    Params(supplier): Params<String>,
) -> laravel::Result<Response> {
    let supplier_id = id("supplier_id", &supplier)?;
    ok(&registry.accounts(&operator, supplier_id).await?)
}

pub async fn store(
    registry: Inject<Registry>,
    Extension(operator): Extension<Operator>,
    Params(supplier): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let supplier_id = id("supplier_id", &supplier)?;
    let form = read(&request)?;
    let account = registry.create_account(&operator, supplier_id, form).await?;
    answer(StatusCode::CREATED, &account)
}

pub async fn update(
    registry: Inject<Registry>,
    Extension(operator): Extension<Operator>,
    Params((supplier, account)): Params<(String, String)>,
    request: Request,
) -> laravel::Result<Response> {
    let supplier_id = id("supplier_id", &supplier)?;
    let account_id = id("account_id", &account)?;
    let form = read(&request)?;
    ok(&registry
        .update_account(&operator, supplier_id, account_id, form)
        .await?)
}
