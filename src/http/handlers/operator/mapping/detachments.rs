//! A supplier's hotel that is taken out of the hotel it was put into.

use abeds_auth::internal::Operator;
use abeds_mapping::detach;
use axum::Extension;
use laravel::prelude::*;
use serde::Deserialize;

use crate::http::answers::ok;
use crate::http::operator::read;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Form {
    property_id: String,
    reason: String,
}

pub async fn store(Extension(operator): Extension<Operator>, request: Request) -> laravel::Result<Response> {
    let form: Form = read(&request)?;
    ok(&detach(&form.property_id, &form.reason, &operator.name).await?)
}
