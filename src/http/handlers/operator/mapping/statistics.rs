//! How many hotels or rooms are mapped, as they were counted last.

use abeds_db::canonical_merges::Entity;
use abeds_db::mapping_stats;
use abeds_foundation::error::ApiError;
use laravel::prelude::*;

use super::invalid;
use crate::http::answers::{ok, refused};

#[laravel::query]
pub struct Wanted {
    #[default]
    entity: String,
}

pub async fn show(Query(wanted): Query<Wanted>) -> laravel::Result<Response> {
    let entity = match wanted.entity.as_str() {
        "" | "hotel" => Entity::Hotel,
        "room" => Entity::Room,
        _ => return Err(invalid("entity", "entity must be hotel or room")),
    };
    let statistics = mapping_stats::latest(entity).await?;
    let none = "no mapping statistics have been computed yet; the server computes them in the background shortly after \
                start";
    ok(&statistics.ok_or_else(|| refused(ApiError::not_found(none)))?)
}
