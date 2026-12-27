//! What an operator says about one pair.

use abeds_auth::internal::Operator;
use abeds_mapping::{accept, reject};
use axum::Extension;
use laravel::prelude::*;
use serde::Deserialize;

use super::invalid;
use crate::http::answers::{id, ok};
use crate::http::operator::read;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Form {
    action: String,
}

/// Both words are final, so one that is neither is a mistake and no rejection.
pub async fn store(
    Extension(operator): Extension<Operator>,
    Params(proposal): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let id = id("id", &proposal)?;
    let form: Form = read(&request)?;
    let decision = match form.action.to_lowercase().as_str() {
        "accept" => accept(id, &operator.name).await?,
        "reject" => reject(id, &operator.name).await?,
        _ => return Err(invalid("action", "action must be accept or reject")),
    };
    ok(&decision)
}
