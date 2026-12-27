//! Hotels that are named by their ids.

use abeds_auth::Principal;
use abeds_partner_api::search::{Places, Searches};
use axum::Extension;
use laravel::prelude::*;

pub async fn store(
    searches: Inject<Searches>,
    Extension(caller): Extension<Principal>,
    request: Request,
) -> laravel::Result<Response> {
    super::answer(&searches, Places::Properties, &caller, &request).await
}
