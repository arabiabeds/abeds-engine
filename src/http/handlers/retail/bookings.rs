//! The bookings of the user's agency and of those below it.

use std::sync::Arc;

use abeds_retail::{BookingList, BookingPage, RetailService};
use laravel::prelude::*;
use serde::Serialize;

use super::Page;
use crate::http::retail::{Agent, answer, id, ok, read};
use crate::http::sessions::Session;

#[laravel::query]
pub struct Wanted {
    #[default]
    status: String,
    #[default]
    q: String,
    #[default]
    from: String,
    #[default]
    to: String,
    #[default]
    agency_id: i64,
    #[default]
    sort: String,
}

#[derive(Serialize)]
struct Bookings {
    total: u64,
    bookings: Vec<BookingPage>,
}

impl From<Wanted> for BookingList {
    fn from(wanted: Wanted) -> Self {
        Self {
            status: wanted.status,
            text: wanted.q,
            from: wanted.from,
            to: wanted.to,
            agency_id: wanted.agency_id,
            sort: wanted.sort,
            ..Self::default()
        }
    }
}

pub async fn index(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Query(wanted): Query<Wanted>,
    Query(page): Query<Page>,
) -> laravel::Result<Response> {
    let list = BookingList {
        limit: page.limit,
        offset: page.offset,
        ..wanted.into()
    };
    let (total, bookings) = service.bookings(&who, &list).await?;
    ok(&Bookings { total, bookings })
}

/// Books a quote.
pub async fn store(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    request: Request,
) -> laravel::Result<Response> {
    let Session(recorder) = Session::of(&request);
    let service: Arc<RetailService> = service.into();
    let booking = service.book(&who, recorder, read(&request)?).await?;
    answer(StatusCode::CREATED, &booking)
}

pub async fn show(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(booking): Params<String>,
) -> laravel::Result<Response> {
    ok(&service.booking(&who, id("booking_id", &booking)?).await?)
}
