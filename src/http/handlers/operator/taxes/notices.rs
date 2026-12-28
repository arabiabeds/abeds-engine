//! The legal text a supplier wants beside its taxes. Only its code travels: an agency must not learn from the text who the
//! supplier is.

use abeds_auth::internal::Operator;
use abeds_db::tax_names;
use abeds_search::SearchService;
use axum::Extension;
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use super::{invalid, reload, supplier_code};
use crate::http::answers::ok;
use crate::http::operator::read;

/// Every page that shows taxes has the text of each code.
pub const CODES: [&str; 1] = ["tax_recovery"];

#[derive(Default, Deserialize)]
#[serde(default)]
struct Form {
    /// Takes the text away when it is missing or empty.
    notice: Option<String>,
}

#[derive(Serialize)]
struct Saved<'a> {
    supplier_code: String,
    notice: &'a str,
}

pub async fn update(
    search: Inject<SearchService>,
    Extension(operator): Extension<Operator>,
    Params(supplier): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let supplier_code = supplier_code(&supplier)?;
    let form: Form = read(&request)?;
    let notice = form.notice.as_deref().unwrap_or_default().trim();
    if !notice.is_empty() && !CODES.contains(&notice) {
        let message = format!("notice is empty (none) or one of: {}", CODES.join(", "));
        return Err(invalid("notice", &message));
    }
    tax_names::set_notice(&supplier_code, notice, &operator.name).await?;
    reload(&search).await;
    ok(&Saved { supplier_code, notice })
}
