//! Everything the page of the tax names shows at once.

use abeds_db::tax_names::{self, Mapping, Notice, TaxType, UnmappedName};
use laravel::prelude::*;
use serde::Serialize;

use super::{notices, types};
use crate::http::answers::ok;

#[derive(Serialize)]
struct Shown {
    types: Vec<TaxType>,
    mappings: Vec<Mapping>,
    notices: Vec<Notice>,
    unmapped: Vec<UnmappedName>,
    /// What an operator can choose from.
    categories: [&'static str; 5],
    notice_codes: [&'static str; 1],
}

pub async fn show() -> laravel::Result<Response> {
    ok(&Shown {
        types: tax_names::types().await?,
        mappings: tax_names::mappings().await?,
        notices: tax_names::notices().await?,
        unmapped: tax_names::unmapped().await?,
        categories: types::CATEGORIES,
        notice_codes: notices::CODES,
    })
}
