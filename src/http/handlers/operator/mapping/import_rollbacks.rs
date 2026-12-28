//! Marks an uploaded list as a mistake.

use abeds_auth::internal::Operator;
use abeds_mapping::roll_back;
use axum::Extension;
use laravel::prelude::*;

use crate::http::answers::{id, ok};

pub async fn store(
    Extension(operator): Extension<Operator>,
    Params(import): Params<String>,
) -> laravel::Result<Response> {
    ok(&roll_back(id("import_id", &import)?, &operator.name).await?)
}
