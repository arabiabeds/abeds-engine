//! Whether the server works, for whatever looks after it.

use laravel::prelude::*;

/// The same as at the address of the portal, where the partner API answers it.
pub async fn show() -> Response {
    Response::new(abeds_partner_api::rest::meta::health().await)
}
