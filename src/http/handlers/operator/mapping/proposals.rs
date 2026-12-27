//! The queue of the pairs of hotels.

use abeds_mapping::{Selection, hotel_queue};
use laravel::prelude::*;

use super::{PAGE, invalid, limit, offset, or_pending};
use crate::http::answers::ok;

#[laravel::query]
pub struct Wanted {
    #[default]
    status: String,
    #[default]
    leg: String,
    #[default]
    class: String,
    #[default]
    mutual: String,
    #[default]
    members: String,
    #[default]
    sort: String,
    #[default]
    limit: i64,
    #[default]
    offset: String,
    #[default]
    min_score: String,
    #[default]
    name_below: String,
}

pub async fn index(Query(wanted): Query<Wanted>) -> laravel::Result<Response> {
    let offset = offset(&wanted.offset)?;
    let selection = Selection {
        leg: &wanted.leg,
        class: &wanted.class,
        mutual: &wanted.mutual,
        members: &wanted.members,
        min_score: share("min_score", &wanted.min_score)?,
        name_below: share("name_below", &wanted.name_below)?,
    };
    let (status, limit) = (or_pending(&wanted.status), limit(wanted.limit, PAGE, PAGE));
    ok(&hotel_queue(status, selection, &wanted.sort, offset, limit).await?)
}

/// A score or a likeness. An empty text is 0, which filters nothing.
fn share(field: &str, text: &str) -> laravel::Result<f64> {
    if text.is_empty() {
        return Ok(0.0);
    }
    let share = text.parse().ok().filter(|share| (0.0..=1.0).contains(share));
    share.ok_or_else(|| invalid(field, &format!("{field} must be a number between 0 and 1")))
}
