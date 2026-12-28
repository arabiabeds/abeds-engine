//! Merges what an uploaded list asks for.

use abeds_auth::internal::Operator;
use abeds_mapping::commit;
use axum::Extension;
use laravel::prelude::*;
use serde::Deserialize;

use crate::http::answers::{id, ok};
use crate::http::operator::read;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Form {
    /// Missing when the upload has said it.
    force: Option<bool>,
}

pub async fn store(
    Extension(operator): Extension<Operator>,
    Params(import): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let id = id("import_id", &import)?;
    let has_form = request.content().is_some_and(|body| !body.is_empty());
    let form: Form = if has_form { read(&request)? } else { Form::default() };
    ok(&commit(id, form.force, &operator.name).await?)
}
