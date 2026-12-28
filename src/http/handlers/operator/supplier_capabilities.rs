//! What a supplier can do.

use std::collections::BTreeMap;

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
    let capabilities: BTreeMap<String, bool> = read(&request)?;
    ok(&registry.set_capabilities(&operator, supplier_id, &capabilities).await?)
}
