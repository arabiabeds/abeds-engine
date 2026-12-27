//! The protocols a supplier can be reached over.

use abeds_db::supplier_profiles::Adapter;
use abeds_registry::Registry;
use laravel::prelude::*;
use serde::Serialize;

use crate::http::answers::ok;

#[derive(Serialize)]
struct Adapters {
    total: usize,
    adapters: Vec<Adapter>,
}

pub async fn index(registry: Inject<Registry>) -> laravel::Result<Response> {
    let adapters = registry.adapters().await?;
    ok(&Adapters {
        total: adapters.len(),
        adapters,
    })
}
