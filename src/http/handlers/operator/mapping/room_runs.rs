//! A run over the rooms of one hotel or of the first hotels, which fills the queue.

use abeds_mapping::propose_rooms;
use laravel::prelude::*;

use super::limit;
use crate::http::answers::ok;

/// Rooms of suppliers, and not pairs.
const USUAL: i64 = 2_000;
const MOST: i64 = 10_000;

#[laravel::query]
pub struct Wanted {
    #[default]
    hotel_id: String,
    #[default]
    limit: i64,
}

pub async fn store(Query(wanted): Query<Wanted>) -> laravel::Result<Response> {
    let hotel_id = Some(wanted.hotel_id.as_str()).filter(|id| !id.is_empty());
    ok(&propose_rooms(hotel_id, limit(wanted.limit, USUAL, MOST)).await?)
}
