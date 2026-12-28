//! The name of the caller's organization, and the currency a search without one is priced in. Viewers read it for the
//! search form.

use abeds_auth::Principal;
use abeds_auth::internal::{Operator, workplace};
use abeds_booking::is_shown_in;
use abeds_db::organizations;
use abeds_foundation::error::ApiError;
use abeds_search::normalize_currency;
use axum::Extension;
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use crate::http::answers::{ok, refused};
use crate::http::operator::read;

#[derive(Serialize)]
struct Settings {
    organization_id: i64,
    name: String,
    default_currency: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Change {
    default_currency: String,
}

pub async fn show(Extension(caller): Extension<Principal>) -> laravel::Result<Response> {
    settings(workplace(&caller)).await
}

pub async fn update(Extension(operator): Extension<Operator>, request: Request) -> laravel::Result<Response> {
    let Change { default_currency } = read(&request)?;
    let currency = normalize_currency(&default_currency);
    if !is_shown_in(&currency) {
        let error = ApiError::invalid(format!("unsupported currency: {default_currency}"));
        return Err(refused(error.with_field("default_currency")));
    }
    organizations::set_default_currency(operator.organization_id, &currency).await?;
    settings(operator.organization_id).await
}

async fn settings(organization_id: i64) -> laravel::Result<Response> {
    let organization = organizations::find(organization_id).await?;
    let organization = organization.ok_or_else(|| refused(ApiError::not_found("no such organization")))?;
    ok(&Settings {
        organization_id: organization.id,
        name: organization.name,
        default_currency: organization.default_currency,
    })
}
