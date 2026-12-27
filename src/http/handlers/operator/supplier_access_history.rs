//! The journal of what a client or an agency may be served.

use abeds_auth::internal::Operator;
use abeds_db::supplier_access::{Event, Holder};
use abeds_registry::Registry;
use axum::Extension;
use laravel::prelude::*;
use serde::Serialize;

use crate::http::answers::ok;
use crate::http::operator::History;

#[derive(Serialize)]
struct Changes {
    /// All there are, whatever the limit is.
    total: i64,
    events: Vec<Event>,
}

pub async fn index(
    registry: Inject<Registry>,
    Extension(operator): Extension<Operator>,
    Extension(holder): Extension<Holder>,
    Query(wanted): Query<History>,
) -> laravel::Result<Response> {
    let (total, events) = registry.access_history(&operator, holder, wanted.limit()?).await?;
    ok(&Changes { total, events })
}
