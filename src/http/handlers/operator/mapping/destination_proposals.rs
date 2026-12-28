//! The queue of the pairs of destinations.

use abeds_mapping::destination_queue;
use laravel::prelude::*;

use super::{PAGE, limit, offset, or_pending};
use crate::http::answers::ok;

#[laravel::query]
pub struct Wanted {
    #[default]
    status: String,
    #[default]
    limit: i64,
    #[default]
    offset: String,
}

pub async fn index(Query(wanted): Query<Wanted>) -> laravel::Result<Response> {
    let (offset, limit) = (offset(&wanted.offset)?, limit(wanted.limit, PAGE, PAGE));
    ok(&destination_queue(or_pending(&wanted.status), offset, limit).await?)
}
