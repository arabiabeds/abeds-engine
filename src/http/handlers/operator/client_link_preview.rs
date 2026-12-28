//! What a link would do to the money of both, before anybody makes it.

use abeds_auth::internal::Operator;
use abeds_retail::RetailService;
use axum::Extension;
use laravel::prelude::*;

use crate::http::answers::{id, ok};

#[laravel::query]
pub struct Wanted {
    /// Empty for the agency the client has.
    #[default]
    agency_id: String,
    #[default]
    credit_source: String,
}

pub async fn show(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Params(client): Params<String>,
    Query(wanted): Query<Wanted>,
) -> laravel::Result<Response> {
    let client_id = id("client_id", &client)?;
    let agency_id = match &*wanted.agency_id {
        "" => None,
        agency => Some(id("agency_id", agency)?),
    };
    let desk = service.desk(&operator);
    ok(&desk.preview_link(client_id, agency_id, &wanted.credit_source).await?)
}
