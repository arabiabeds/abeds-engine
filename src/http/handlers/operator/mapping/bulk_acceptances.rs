//! Accepts everything the queue of the hotels shows above a score, one page per request.

use abeds_auth::internal::Operator;
use abeds_mapping::{Selection, accept_all};
use axum::Extension;
use laravel::prelude::*;
use serde::Deserialize;

use super::{PAGE, invalid, limit};
use crate::http::answers::ok;
use crate::http::operator::read;

/// The score from which a matching run merges by itself.
const SURE: f64 = 0.95;
/// Nobody may merge what is as likely wrong as right without looking at it.
const LEAST: f64 = 0.5;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Form {
    leg: String,
    class: String,
    mutual: String,
    members: String,
    min_score: Option<f64>,
    limit: i64,
}

pub async fn store(Extension(operator): Extension<Operator>, request: Request) -> laravel::Result<Response> {
    let form: Form = read(&request)?;
    let min_score = form.min_score.unwrap_or(SURE);
    if !(LEAST..=1.0).contains(&min_score) {
        return Err(invalid("min_score", "min_score must be between 0.5 and 1"));
    }
    let selection = Selection {
        leg: &form.leg,
        class: &form.class,
        mutual: &form.mutual,
        members: &form.members,
        min_score,
        name_below: 0.0,
    };
    // One that asks for more than a page gets a whole one, like one that asks for none.
    let limit = limit(form.limit, PAGE, PAGE);
    ok(&accept_all(selection, limit, &operator.name).await?)
}
