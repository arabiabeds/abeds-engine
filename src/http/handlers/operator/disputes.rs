//! What agencies complain about, and how the Cases stand. Our staff answers in Salesforce, so there is only this list.

use abeds_auth::internal::Operator;
use abeds_retail::{FollowedDispute, RetailService};
use axum::Extension;
use laravel::prelude::*;
use serde::Serialize;

use crate::http::answers::ok;
use crate::http::handlers::retail::Page;

#[laravel::query]
pub struct Wanted {
    #[default]
    status: String,
}

#[derive(Serialize)]
struct Disputes {
    total: i64,
    disputes: Vec<FollowedDispute>,
}

pub async fn index(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Query(wanted): Query<Wanted>,
    Query(page): Query<Page>,
) -> laravel::Result<Response> {
    let desk = service.desk(&operator);
    let (total, disputes) = desk.disputes(&wanted.status, page.limit, page.offset).await?;
    ok(&Disputes { total, disputes })
}
