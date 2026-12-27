//! How a supplier is reached. A profile has the id of its adapter: there is one for each.

use abeds_auth::internal::Operator;
use abeds_db::supplier_profiles::Profile;
use abeds_registry::Registry;
use axum::Extension;
use laravel::prelude::*;
use serde::Serialize;

use crate::http::answers::{id, ok};
use crate::http::operator::read;

#[derive(Serialize)]
struct Profiles {
    profiles: Vec<Profile>,
}

pub async fn index(
    registry: Inject<Registry>,
    Extension(operator): Extension<Operator>,
    Params(supplier): Params<String>,
) -> laravel::Result<Response> {
    let supplier_id = id("supplier_id", &supplier)?;
    let profiles = registry.profiles(&operator, supplier_id).await?;
    ok(&Profiles { profiles })
}

pub async fn update(
    registry: Inject<Registry>,
    Extension(operator): Extension<Operator>,
    Params((supplier, adapter)): Params<(String, String)>,
    request: Request,
) -> laravel::Result<Response> {
    let supplier_id = id("supplier_id", &supplier)?;
    let adapter_id = id("adapter_id", &adapter)?;
    let form = read(&request)?;
    ok(&registry.save_profile(&operator, supplier_id, adapter_id, form).await?)
}
