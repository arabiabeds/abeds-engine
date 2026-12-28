//! The hotels of a place, around a point or on a part of the map.

use abeds_auth::Principal;
use abeds_partner_api::search::{Places, Searches};
use axum::Extension;
use laravel::prelude::*;

pub async fn store(
    searches: Inject<Searches>,
    Extension(caller): Extension<Principal>,
    request: Request,
) -> laravel::Result<Response> {
    super::answer(&searches, Places::Location, &caller, &request).await
}
