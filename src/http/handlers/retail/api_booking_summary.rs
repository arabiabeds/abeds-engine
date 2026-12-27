//! What the bookings of the agency's API client come to in a period, and its next stays.

use abeds_retail::{Period, RetailService};
use laravel::prelude::*;

use crate::http::retail::{Agent, ok};

#[laravel::query]
pub struct Wanted {
    #[default]
    from: String,
    #[default]
    to: String,
    /// `checkin` for the days of arrival. Anything else stands for those on which the bookings were made.
    #[default]
    by: String,
}

pub async fn show(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Query(wanted): Query<Wanted>,
) -> laravel::Result<Response> {
    let period = Period {
        from: wanted.from,
        to: wanted.to,
        is_by_checkin: wanted.by == "checkin",
        ..Period::default()
    };
    ok(&service.api_summary(&who, period).await?)
}
