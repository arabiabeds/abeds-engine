//! The bookings a test credential reads.
//!
//! Nothing of a test is stored, so every itinerary that begins with `TEST-` is answered: with a made-up
//! stay in one room that is always the same for the same itinerary. Only a booking of several rooms is
//! remembered as it was made, because a client could not try out giving up a single room otherwise.

use abeds_db::bookings::Booking;
use abeds_foundation::error::ApiError;
use abeds_search::request::DEFAULT_CHECKIN_DAYS;
use abeds_search::sandbox::{self, DEFAULT_CURRENCY};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, ToSpan as _};

use crate::booked::Itinerary;
use crate::ledger::in_books;
use crate::{BookingService, Buyer, Created};

/// What the itinerary of a test booking begins with.
pub(crate) const TEST_ITINERARY: &str = "TEST-";

/// How many bookings are remembered, and for how long.
pub(crate) const REMEMBERED: usize = 10_000;
const REMEMBERED_FOR: SignedDuration = SignedDuration::from_hours(24);

impl Buyer {
    /// Whether this is a booking of test mode. For a live credential it is just one that does not exist.
    pub(crate) fn tests(&self, itinerary_id: &str) -> bool {
        self.is_test && itinerary_id.starts_with(TEST_ITINERARY)
    }
}

impl BookingService {
    pub(crate) fn remember(&self, buyer: &Buyer, created: &Created) {
        if created.booking.rooms.len() < 2 {
            return;
        }
        let itinerary = Itinerary {
            booking: created.booking.clone(),
            links: Default::default(),
            test_guest: created.test_guest.clone(),
        };
        let id = itinerary.booking.itinerary_id.clone();
        let now = (self.clock)();
        self.test_bookings
            .keep(id, &buyer.tenant, now + REMEMBERED_FOR, itinerary, now);
    }

    pub(crate) fn test_booking(&self, buyer: &Buyer, itinerary_id: &str) -> Result<Itinerary, ApiError> {
        let now = (self.clock)();
        if let Some(itinerary) = self.test_bookings.get(itinerary_id, &buyer.tenant, now) {
            return Ok(itinerary);
        }
        let mut booking = made_up(itinerary_id, now);
        let sale = in_books(booking.total, &booking.currency, &self.search.setup().fx)?;
        booking.sale_sar = sale.sar;
        booking.sale_usd = sale.usd;
        booking.sale_eur = sale.eur;
        booking.sale_to_sar_rate = sale.to_sar_rate;
        booking.sale_to_usd_rate = sale.to_usd_rate;
        booking.sale_to_eur_rate = sale.to_eur_rate;
        Ok(Itinerary {
            booking,
            ..Default::default()
        })
    }
}

/// A stay some weeks from now. All its numbers come from the itinerary, and clients have written their
/// tests against them.
fn made_up(itinerary_id: &str, now: Timestamp) -> Booking {
    let seed = sandbox::seed(&["synthetic-booking", itinerary_id]);
    let nights = 2 + (seed % 5) as u32;
    let today = TimeZone::UTC.to_datetime(now).date();
    let checkin = today + (DEFAULT_CHECKIN_DAYS + ((seed >> 7) % 40) as i64).days();
    let nightly = sandbox::nightly(&sandbox::Stay {
        property_id: itinerary_id,
        room_id: "sandbox-room",
        star: 3.0 + ((seed >> 11) % 5) as f64 / 2.0,
        checkin,
        nights,
    });
    let made_at = now - SignedDuration::from_hours(24);
    Booking {
        booking_id: format!("TEST-BKG-{}", &format!("{seed:016X}")[..10]),
        itinerary_id: itinerary_id.to_owned(),
        property_id: (1_000_000 + seed % 9_000_000).to_string(),
        property_name: "ArabiaBeds Sandbox Hotel".to_owned(),
        room_id: "sandbox-room".to_owned(),
        room_name: "Sandbox Deluxe King Room".to_owned(),
        rate_id: "rate_sandbox_flex".to_owned(),
        checkin,
        checkout: checkin + i64::from(nights).days(),
        adults: 2,
        room_count: 1,
        status: "CONFIRMED".to_owned(),
        // Cut off after the cents, not rounded.
        total: (nightly * f64::from(nights) * 100.0).trunc() / 100.0,
        currency: DEFAULT_CURRENCY.to_owned(),
        refundable: true,
        guest_first_name: "Test".to_owned(),
        guest_last_name: "Test".to_owned(),
        guest_email: "sandbox@arabiabeds.online".to_owned(),
        hotel_confirmation_number: format!("HCN-{}", &format!("{:016X}", seed >> 16)[..6]),
        created_at: made_at,
        updated_at: made_at,
        ..Default::default()
    }
}
