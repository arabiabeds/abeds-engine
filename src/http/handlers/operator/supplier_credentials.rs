//! The credentials of a supplier, for whoever may see them. Every look is noted.

use abeds_auth::internal::Operator;
use abeds_registry::Registry;
use axum::Extension;
use laravel::prelude::*;
use serde::Serialize;

use crate::http::answers::{id, ok};

#[derive(Serialize)]
struct Credentials<T> {
    credentials: T,
}

/// Those of every profile, by its adapter.
pub async fn index(
    registry: Inject<Registry>,
    Extension(operator): Extension<Operator>,
    Params(supplier): Params<String>,
) -> laravel::Result<Response> {
    let supplier_id = id("supplier_id", &supplier)?;
    let credentials = registry.credentials(&operator, supplier_id, None).await?;
    ok(&Credentials { credentials })
}

/// Those of one profile.
pub async fn show(
    registry: Inject<Registry>,
    Extension(operator): Extension<Operator>,
    Params((supplier, adapter)): Params<(String, String)>,
) -> laravel::Result<Response> {
    let supplier_id = id("supplier_id", &supplier)?;
    let adapter_id = id("adapter_id", &adapter)?;
    let by_adapter = registry.credentials(&operator, supplier_id, Some(adapter_id)).await?;
    let credentials = by_adapter.into_values().next();
    ok(&Credentials { credentials })
}
