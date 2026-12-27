//! More spellings that find a region, such as "Mecca" for Makkah.

use abeds_auth::internal::Operator;
use abeds_db::geography;
use abeds_foundation::error::ApiError;
use axum::Extension;
use laravel::db;
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use super::{invalid, needs_region, shown};
use crate::http::answers::{id, ok, refused};
use crate::http::operator::read;

const LONGEST: usize = 256;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Form {
    alias: String,
}

#[derive(Serialize)]
struct Deleted {
    deleted: bool,
    alias_id: i64,
}

pub async fn store(
    Extension(operator): Extension<Operator>,
    Params(region): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let form: Form = read(&request)?;
    let alias = form.alias.trim();
    if alias.is_empty() {
        return Err(invalid("alias", "alias is required"));
    }
    if !(2..=LONGEST).contains(&alias.chars().count()) {
        let message = "alias must be between 2 and 256 characters; autocomplete ignores anything shorter";
        return Err(invalid("alias", message));
    }
    let added = geography::add_alias(&region, alias, &operator.name).await;
    added.map_err(|error| {
        if db::is_unique_violation(&error) {
            let message =
                format!("the alias {alias} already resolves to a region; an alias points at exactly one region");
            return refused(ApiError::invalid(message));
        }
        needs_region(error, &region)
    })?;
    shown(StatusCode::CREATED, &region).await
}

pub async fn destroy(Params(alias): Params<String>) -> laravel::Result<Response> {
    let alias_id = id("alias_id", &alias)?;
    if !geography::forget_alias(alias_id).await? {
        return Err(refused(ApiError::not_found("no such alias")));
    }
    ok(&Deleted {
        deleted: true,
        alias_id,
    })
}
