//! The bookings of the API client that is linked to the user's agency. Whoever has none reads that there is no such
//! address.

use abeds_retail::{ApiBooking, ApiBookingList, RetailService};
use laravel::prelude::*;
use serde::Serialize;

use super::Page;
use crate::http::retail::{Agent, ok};

#[laravel::query]
pub struct Wanted {
    #[default]
    status: String,
    #[default]
    from: String,
    #[default]
    to: String,
    #[default]
    itinerary_id: String,
    #[default]
    client_reference: String,
    #[default]
    email: String,
    #[default]
    sort: String,
}

#[derive(Serialize)]
struct Listed {
    total: u64,
    bookings: Vec<ApiBooking>,
}

pub async fn index(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Query(wanted): Query<Wanted>,
    Query(page): Query<Page>,
) -> laravel::Result<Response> {
    let list = ApiBookingList {
        status: wanted.status,
        from: wanted.from,
        to: wanted.to,
        itinerary_id: wanted.itinerary_id,
        client_reference: wanted.client_reference,
        email: wanted.email,
        sort: wanted.sort,
        limit: page.limit,
        offset: page.offset,
    };
    let (total, bookings) = service.api_bookings(&who, &list).await?;
    ok(&Listed { total, bookings })
}

pub async fn show(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(itinerary_id): Params<String>,
) -> laravel::Result<Response> {
    ok(&service.api_booking(&who, &itinerary_id).await?)
}
