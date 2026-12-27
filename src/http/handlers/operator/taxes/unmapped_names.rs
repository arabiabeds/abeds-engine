//! The names that suppliers send and nobody has mapped.

use abeds_db::tax_names;
use abeds_foundation::error::ApiError;
use laravel::prelude::*;

use super::Wanted;
use super::names::Deleted;
use crate::http::answers::{ok, refused};

/// Takes a name from the list. It comes back when the supplier sends it again.
pub async fn destroy(Query(wanted): Query<Wanted>) -> laravel::Result<Response> {
    let (supplier_code, name) = wanted.key()?;
    if !tax_names::forget_unmapped(&supplier_code, &name).await? {
        return Err(refused(ApiError::not_found("no such unmapped name")));
    }
    ok(&Deleted {
        deleted: true,
        supplier_code,
        name,
    })
}
