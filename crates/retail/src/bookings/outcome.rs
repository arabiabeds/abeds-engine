//! How a pending booking ends.
//!
//! A create can end without an answer, and a crash can come between the reservation and the answer. The platform goes
//! on asking the supplier. Until it knows, the booking stays pending with every charge as reserved, and nobody's money
//! moves:
//!
//! ```text
//! the platform has           the booking becomes
//! CONFIRMED | PENDING        confirmed | on_request, and the cards are charged
//! BOOKING                    stays pending, and the cards are held
//! FAILED, or no booking      failed, every charge is given back and the cards are given free
//! ```
//!
//! That happens when somebody opens the booking, or in the pass every minute, whichever comes first. Every step takes
//! the row only while it is pending, so it is done once.
//!
//! The two rows find each other by the reference our booking gave its create.

use std::time::Duration;

use abeds_db::Result;
use abeds_db::bookings::{self, Booking};
use abeds_db::retail_bookings::{self, CONFIRMED, ON_REQUEST, PENDING, RetailBooking};
use jiff::SignedDuration;
use laravel::db;

use super::tenant_of;
use crate::RetailService;
use crate::letters::{News, tell};

/// Who gives the money back in the ledger. The Go service writes the same.
const ACTOR: &str = "system:create-follow-up";

/// A booking this old that follows no create was left behind by a crash: every create has ended long before.
const LOST_AFTER: SignedDuration = SignedDuration::from_mins(10);

/// How many bookings one pass looks at.
const BATCH: i64 = 100;

/// The waits before each attempt to read the platform's booking. A short trouble of the database is over by the last.
const WAITS: [Duration; 3] = [Duration::ZERO, Duration::from_millis(200), Duration::from_secs(1)];

/// What our booking calls itself at the platform.
pub(super) fn reference_of(id: i64) -> String {
    format!("retail-{id}")
}

impl RetailService {
    /// Ends the pending bookings whose create has ended. One that cannot be read is left for the next pass.
    pub async fn settle_open(&self) -> Result<()> {
        let lost_before = (self.clock)() - LOST_AFTER;
        for booking in retail_bookings::without_outcome(lost_before, BATCH).await? {
            let id = booking.id;
            if let Err(error) = self.settle_one(booking).await {
                tracing::error!(%error, id, "a pending booking of an agency could not be settled");
            }
        }
        Ok(())
    }

    /// Confirms the bookings on request whose hotel has said yes.
    pub async fn confirm_answered(&self) -> Result<()> {
        let confirmed = retail_bookings::confirm_answered().await?;
        if !confirmed.is_empty() {
            tracing::info!(bookings = ?confirmed, "bookings on request are confirmed");
        }
        for id in confirmed {
            tell(id, News::Answered);
        }
        Ok(())
    }

    async fn settle_one(&self, booking: RetailBooking) -> Result<()> {
        if booking.followed_itinerary().is_some() || !self.handles_money_of(&booking) {
            self.settle(booking).await?;
            return Ok(());
        }
        let id = booking.id;
        match self.create_of(id, &tenant_of(&booking)).await? {
            None => {
                let payment_id = booking.payment_session_id.as_deref();
                if self.not_booked(id, payment_id, &not_confirmed("missing"), ACTOR).await {
                    tell(id, News::Failed);
                }
            }
            Some(platform) => {
                self.follow(id, &platform.itinerary_id).await;
                if let Some(booking) = retail_bookings::find(id).await? {
                    self.settle(booking).await?;
                }
            }
        }
        Ok(())
    }

    /// The booking as it stands once the platform's outcome is written down. It comes back as it is while there is
    /// none.
    pub(super) async fn settle(&self, booking: RetailBooking) -> Result<RetailBooking> {
        let Some(itinerary_id) = booking.followed_itinerary() else {
            return Ok(booking);
        };
        // The cards have to be charged or given free together with this.
        if !self.handles_money_of(&booking) {
            return Ok(booking);
        }
        let payment_id = booking.payment_session_id.as_deref();
        let status = bookings::status_of(itinerary_id, &tenant_of(&booking)).await?;
        match status.as_deref() {
            Some("BOOKING") => return Ok(booking),
            Some(status @ ("CONFIRMED" | "PENDING")) => {
                self.booked(booking.id, payment_id, itinerary_id, status, false).await;
            }
            status => {
                let status = status.unwrap_or("missing").to_lowercase();
                let reason = not_confirmed(&status);
                if self.not_booked(booking.id, payment_id, &reason, ACTOR).await {
                    tell(booking.id, News::Failed);
                }
            }
        }
        let settled = retail_bookings::find(booking.id).await?;
        Ok(settled.unwrap_or(booking))
    }

    /// What the platform holds for our booking, or `None` when no supplier has it. An error is not "none".
    pub(super) async fn create_of(&self, id: i64, tenant: &str) -> Result<Option<Booking>> {
        let mut found = Ok(None);
        for wait in WAITS {
            tokio::time::sleep(wait).await;
            found = bookings::find_by_reference(tenant, &reference_of(id)).await;
            if found.is_ok() {
                break;
            }
        }
        found
    }

    /// The next three write one step down. When that fails the row stays pending, and the pass finds it again.
    ///
    /// The money of the cards is asked for while the booking is still pending. Nobody can cancel it until then, or a
    /// card would be charged that the cancellation knew nothing of.
    ///
    /// The agency is told, except of a confirmed booking whose old one has yet to go: the change tells of both.
    pub(super) async fn booked(
        &self,
        id: i64,
        payment_id: Option<&str>,
        itinerary_id: &str,
        platform_status: &str,
        is_change: bool,
    ) {
        if let Some(payment_id) = payment_id {
            self.capture(payment_id, id).await;
        }
        let status = match platform_status {
            PLATFORM_PENDING => ON_REQUEST,
            _ => CONFIRMED,
        };
        match retail_bookings::confirm(id, itinerary_id, status).await {
            Ok(Some(replaces)) if (replaces || is_change) && status == CONFIRMED => {}
            Ok(Some(_)) => tell(id, News::Made),
            Ok(None) => tracing::warn!(id, itinerary_id, "a booking had its outcome already"),
            Err(error) => tracing::error!(%error, id, itinerary_id, "a booking was made and is still {PENDING}"),
        }
    }

    /// `true` when this is what ended it.
    pub(super) async fn not_booked(&self, id: i64, payment_id: Option<&str>, reason: &str, actor: &str) -> bool {
        let failed = db::transaction(async |tx| retail_bookings::fail(tx, id, reason, actor).await);
        match failed.await {
            Ok(true) => {
                tracing::info!(id, reason, "a booking was not made; its charges were given back");
                if let Some(payment_id) = payment_id {
                    self.give_up(payment_id, reason).await;
                }
                return true;
            }
            Ok(false) => tracing::warn!(id, reason, "a booking had its outcome already"),
            Err(error) => tracing::error!(%error, id, reason, "a booking was not made and is still charged"),
        }
        false
    }

    pub(super) async fn follow(&self, id: i64, itinerary_id: &str) {
        tracing::warn!(
            id,
            itinerary_id,
            "nobody knows yet whether a booking was made; it is followed"
        );
        if let Err(error) = retail_bookings::follow(id, itinerary_id).await {
            tracing::error!(%error, id, itinerary_id, "a booking does not know which create it follows");
        }
    }
}

/// The hotel still has to say yes.
const PLATFORM_PENDING: &str = "PENDING";

fn not_confirmed(platform_status: &str) -> String {
    format!("the supplier did not confirm the booking ({platform_status})")
}
