//! The journal of a client's links.

use abeds_auth::internal::Operator;
use abeds_db::client_links::Event;
use abeds_retail::RetailService;
use axum::Extension;
use laravel::prelude::*;
use serde::Serialize;

use crate::http::answers::{id, ok};
use crate::http::operator::History;

#[derive(Serialize)]
struct Changes {
    /// All there are, whatever the limit is.
    total: i64,
    events: Vec<Event>,
}

pub async fn index(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Params(client): Params<String>,
    Query(wanted): Query<History>,
) -> laravel::Result<Response> {
    let client_id = id("client_id", &client)?;
    let (total, events) = service.desk(&operator).link_history(client_id, wanted.limit()?).await?;
    ok(&Changes { total, events })
}
