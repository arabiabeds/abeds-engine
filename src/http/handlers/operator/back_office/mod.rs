//! The back office of our staff: the bookings of everybody, and what waits for one of us to settle it.
//!
//! The bookings are not limited to the organization of the operator, as in the Go service. Only what names a supplier's
//! cancellations is.

pub mod booking_changes;
pub mod booking_confirmation;
pub mod booking_hotel_number;
pub mod booking_line_hotel_number;
pub mod booking_lines;
pub mod booking_replacements;
pub mod booking_room_cancellations;
pub mod booking_settlement;
pub mod bookings;
pub mod change_request_letter;
pub mod change_request_settlement;
pub mod change_requests;
pub mod price_dispute_settlement;
pub mod price_disputes;
pub mod room_cancellations;
pub mod room_settlement;
pub mod stats;
pub mod webhook_deliveries;
pub mod webhook_redelivery;

use abeds_auth::internal::Operator;
use serde::Deserialize;

/// The rows of a list when nobody says how many.
const USUAL: i64 = 50;

/// The most rows of most lists.
const MOST: i64 = 200;

/// Which part of a list a page wants. A number that is none, or one that makes no sense, gives the usual part.
#[laravel::query]
pub struct Wanted {
    #[default]
    status: String,
    #[default]
    limit: i64,
    #[default]
    offset: i64,
}

impl Wanted {
    fn status(&self) -> &str {
        self.status.trim()
    }

    fn limit(&self, most: i64) -> i64 {
        if self.limit <= 0 { USUAL } else { self.limit.min(most) }
    }

    fn offset(&self) -> i64 {
        self.offset.max(0)
    }
}

/// A hotel's number for a booking or a line.
#[derive(Default, Deserialize)]
#[serde(default)]
struct HotelNumber {
    hcn: String,
}

/// Whose room cancellations an operator sees. A platform owner who has not chosen an organization sees all.
fn organization(operator: &Operator) -> Option<i64> {
    operator.has_chosen.then_some(operator.organization_id)
}
