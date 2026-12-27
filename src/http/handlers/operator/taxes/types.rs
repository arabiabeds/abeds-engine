//! Our own tax types: what a customer reads, and the category a partner counts it in.

use abeds_auth::internal::Operator;
use abeds_db::tax_names;
use abeds_foundation::error::ApiError;
use abeds_search::SearchService;
use axum::Extension;
use laravel::db;
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use super::{LONGEST_CODE, invalid, key, reload};
use crate::http::answers::{ok, refused};
use crate::http::operator::read;

/// What nobody has mapped is `other` too.
pub const CATEGORIES: [&str; 5] = ["tax", "service_fee", "property_fee", "resort_fee", "other"];
const LONGEST_LABEL: usize = 120;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Form {
    category: String,
    label_en: String,
    label_tr: String,
}

#[derive(Serialize)]
struct Deleted {
    deleted: bool,
    code: String,
}

pub async fn update(
    search: Inject<SearchService>,
    Extension(operator): Extension<Operator>,
    Params(code): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let code = key(&code);
    if code.is_empty() || code.len() > LONGEST_CODE {
        return Err(invalid("code", "a tax type code is 1 to 64 characters"));
    }
    // Partners get it, so it stays plain.
    if !code
        .bytes()
        .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_'))
    {
        return Err(invalid("code", "a tax type code holds only a-z, 0-9 and '_'"));
    }
    let form: Form = read(&request)?;
    let category = form.category.trim();
    if !CATEGORIES.contains(&category) {
        let message = format!("category is one of: {}", CATEGORIES.join(", "));
        return Err(invalid("category", &message));
    }
    let (en, tr) = (form.label_en.trim(), form.label_tr.trim());
    for (label, field, language) in [(en, "label_en", "en"), (tr, "label_tr", "tr")] {
        if label.is_empty() {
            return Err(invalid(field, &format!("the {language} name is missing")));
        }
        if label.chars().count() > LONGEST_LABEL {
            let message = format!("the {language} name is longer than 120 characters");
            return Err(invalid(field, &message));
        }
    }
    let saved = tax_names::save_type(&code, category, en, tr, &operator.name).await?;
    reload(&search).await;
    ok(&saved)
}

pub async fn destroy(search: Inject<SearchService>, Params(code): Params<String>) -> laravel::Result<Response> {
    let code = key(&code);
    let deleted = tax_names::delete_type(&code).await.map_err(|error| {
        if db::is_foreign_key_violation(&error) {
            let message = "supplier names are still mapped to this tax type; map them to another type first";
            return refused(ApiError::conflict(message));
        }
        error
    })?;
    if !deleted {
        return Err(refused(ApiError::not_found("no such tax type")));
    }
    reload(&search).await;
    ok(&Deleted { deleted: true, code })
}
