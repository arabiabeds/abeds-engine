//! What the agencies of the tree booked in a period, and who owes whom.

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
    #[default]
    agency_id: i64,
    #[default]
    status: String,
}

impl From<Wanted> for Period {
    fn from(wanted: Wanted) -> Self {
        Self {
            from: wanted.from,
            to: wanted.to,
            is_by_checkin: wanted.by == "checkin",
            agency_id: wanted.agency_id,
            status: wanted.status,
        }
    }
}

pub async fn show(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Query(wanted): Query<Wanted>,
) -> laravel::Result<Response> {
    ok(&service.report(&who, wanted.into()).await?)
}
