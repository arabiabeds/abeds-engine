//! The queue of the pairs of rooms.

use abeds_mapping::room_queue;
use laravel::prelude::*;

use super::{PAGE, limit, or_pending};
use crate::http::answers::ok;

#[laravel::query]
pub struct Wanted {
    #[default]
    status: String,
    #[default]
    limit: i64,
}

pub async fn index(Query(wanted): Query<Wanted>) -> laravel::Result<Response> {
    let limit = limit(wanted.limit, PAGE, PAGE);
    ok(&room_queue(or_pending(&wanted.status), limit).await?)
}
