//! The suppliers of an organization.

use abeds_auth::internal::Operator;
use abeds_db::suppliers::Entry;
use abeds_registry::{Registry, SupplierForm};
use axum::Extension;
use laravel::prelude::*;
use serde::Serialize;

use crate::http::answers::{answer, id, ok};
use crate::http::operator::read;

#[derive(Serialize)]
struct Suppliers {
    total: usize,
    suppliers: Vec<Entry>,
}

#[derive(Serialize)]
struct Deleted {
    deleted: bool,
    supplier_id: i64,
}

pub async fn index(registry: Inject<Registry>, Extension(operator): Extension<Operator>) -> laravel::Result<Response> {
    let suppliers = registry.suppliers(&operator).await?;
    ok(&Suppliers {
        total: suppliers.len(),
        suppliers,
    })
}

pub async fn show(
    registry: Inject<Registry>,
    Extension(operator): Extension<Operator>,
    Params(supplier): Params<String>,
) -> laravel::Result<Response> {
    let supplier_id = id("supplier_id", &supplier)?;
    ok(&registry.supplier(&operator, supplier_id).await?)
}

pub async fn store(
    registry: Inject<Registry>,
    Extension(operator): Extension<Operator>,
    request: Request,
) -> laravel::Result<Response> {
    let form: SupplierForm = read(&request)?;
    answer(StatusCode::CREATED, &registry.create(&operator, form).await?)
}

pub async fn update(
    registry: Inject<Registry>,
    Extension(operator): Extension<Operator>,
    Params(supplier): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let supplier_id = id("supplier_id", &supplier)?;
    let form: SupplierForm = read(&request)?;
    ok(&registry.update(&operator, supplier_id, form).await?)
}

pub async fn destroy(
    registry: Inject<Registry>,
    Extension(operator): Extension<Operator>,
    Params(supplier): Params<String>,
) -> laravel::Result<Response> {
    let supplier_id = id("supplier_id", &supplier)?;
    registry.delete(&operator, supplier_id).await?;
    ok(&Deleted {
        deleted: true,
        supplier_id,
    })
}
