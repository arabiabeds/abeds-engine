//! Which type each name of a supplier is. A name belongs to one type, and to none until somebody says so.

use abeds_auth::internal::Operator;
use abeds_db::tax_names;
use abeds_foundation::error::ApiError;
use abeds_search::SearchService;
use axum::Extension;
use laravel::db;
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use super::{Wanted, invalid, key, reload, supplier_code};
use crate::http::answers::{ok, refused};
use crate::http::operator::read;

const LONGEST_NAME: usize = 120;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Form {
    supplier_code: String,
    name: String,
    tax_type: String,
}

#[derive(Serialize)]
pub(super) struct Deleted {
    pub(super) deleted: bool,
    pub(super) supplier_code: String,
    pub(super) name: String,
}

pub async fn update(
    search: Inject<SearchService>,
    Extension(operator): Extension<Operator>,
    request: Request,
) -> laravel::Result<Response> {
    let form: Form = read(&request)?;
    let supplier_code = supplier_code(&form.supplier_code)?;
    let (name, tax_type) = (key(&form.name), key(&form.tax_type));
    if name.is_empty() || name.chars().count() > LONGEST_NAME {
        let message = "name is the supplier's own line name, 1 to 120 characters";
        return Err(invalid("name", message));
    }
    if tax_type.is_empty() {
        return Err(invalid("tax_type", "tax_type is required"));
    }
    let saved = tax_names::map(&supplier_code, &name, &tax_type, &operator.name).await;
    let saved = saved.map_err(|error| {
        if db::is_foreign_key_violation(&error) {
            return invalid("tax_type", &format!("no tax type {tax_type}; create it first"));
        }
        error
    })?;
    reload(&search).await;
    ok(&saved)
}

/// The name has no type again. It is on the list of unmapped names as soon as the supplier sends it.
pub async fn destroy(search: Inject<SearchService>, Query(wanted): Query<Wanted>) -> laravel::Result<Response> {
    let (supplier_code, name) = wanted.key()?;
    if !tax_names::unmap(&supplier_code, &name).await? {
        return Err(refused(ApiError::not_found("no such mapping")));
    }
    reload(&search).await;
    ok(&Deleted {
        deleted: true,
        supplier_code,
        name,
    })
}
