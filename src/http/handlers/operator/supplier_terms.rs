//! How and when we pay a supplier.

use abeds_auth::internal::Operator;
use abeds_registry::Registry;
use axum::Extension;
use laravel::prelude::*;

use crate::http::answers::{id, ok};
use crate::http::operator::read;

pub async fn update(
    registry: Inject<Registry>,
    Extension(operator): Extension<Operator>,
    Params(supplier): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let supplier_id = id("supplier_id", &supplier)?;
    let terms = read(&request)?;
    ok(&registry.save_terms(&operator, supplier_id, terms).await?)
}
