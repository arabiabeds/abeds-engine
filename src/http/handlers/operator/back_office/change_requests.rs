//! Small wishes for a stay, which a supplier was asked by e-mail.

use abeds_booking::BookingService;
use abeds_db::change_requests::Queued;
use laravel::prelude::*;
use serde::Serialize;

use super::{MOST, Wanted};
use crate::http::answers::{ok, refused};

#[derive(Serialize)]
struct Requests {
    total: i64,
    limit: i64,
    offset: i64,
    change_requests: Vec<Queued>,
}

/// The answer to whatever is done to one request.
#[derive(Serialize)]
pub(super) struct Done {
    pub success: bool,
    pub change_request: Queued,
}

pub async fn index(bookings: Inject<BookingService>, Query(wanted): Query<Wanted>) -> laravel::Result<Response> {
    let (offset, limit) = (wanted.offset(), wanted.limit(MOST));
    let requests = bookings.queued_requests(wanted.status(), offset, limit).await;
    let requests = requests.map_err(refused)?;
    ok(&Requests {
        total: requests.total,
        limit,
        offset,
        change_requests: requests.rows,
    })
}
