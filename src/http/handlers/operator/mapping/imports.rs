//! The lists of pairs that operators upload. The file comes as a text among the other fields.

use abeds_auth::internal::Operator;
use abeds_mapping::upload;
use axum::Extension;
use laravel::prelude::*;
use serde::Deserialize;

use crate::http::answers::answer;
use crate::http::operator::read;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Form {
    filename: String,
    csv: String,
    force: bool,
}

pub async fn store(Extension(operator): Extension<Operator>, request: Request) -> laravel::Result<Response> {
    let form: Form = read(&request)?;
    let upload = upload(&form.filename, &form.csv, form.force, &operator.name).await?;
    answer(StatusCode::CREATED, &upload)
}
