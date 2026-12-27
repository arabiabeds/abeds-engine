//! The stays that were moved, and those moves that did not end well.

use abeds_booking::BookingService;
use abeds_db::booking_changes::Watched;
use laravel::prelude::*;
use serde::Serialize;

use super::{MOST, Wanted};
use crate::http::answers::{ok, refused};

#[derive(Serialize)]
struct Changes {
    total: i64,
    limit: i64,
    offset: i64,
    changes: Vec<Watched>,
}

pub async fn index(bookings: Inject<BookingService>, Query(wanted): Query<Wanted>) -> laravel::Result<Response> {
    let (offset, limit) = (wanted.offset(), wanted.limit(MOST));
    let changes = bookings.watched_changes(wanted.status(), offset, limit).await;
    let changes = changes.map_err(refused)?;
    ok(&Changes {
        total: changes.total,
        limit,
        offset,
        changes: changes.rows,
    })
}
