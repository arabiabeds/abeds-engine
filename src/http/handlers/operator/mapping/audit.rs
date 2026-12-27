//! How right the matching is, as it was measured last.

use abeds_db::matching_audits;
use abeds_foundation::error::ApiError;
use laravel::prelude::*;

use crate::http::answers::{ok, refused};

pub async fn show() -> laravel::Result<Response> {
    let audit = matching_audits::latest().await?;
    // Zeros would read like a very bad result.
    let none = "no matching audit has been recorded yet; run `make audit`";
    ok(&audit.ok_or_else(|| refused(ApiError::not_found(none)))?)
}
