//! Rooms that an agency cancelled while nobody knew what the supplier did.
//!
//! An operator finds that out and settles the rooms at the platform. The booking of the agency waits for it, and then
//! every room is refunded or booked again:
//!
//! ```text
//! at the platform            the room here
//! cancelled                  cancelled, by the terms of the moment the agency asked for it
//! released                   booked again
//! claimed | unknown          stays under review, and the others of the booking with it
//! ```
//!
//! A booking that was cancelled as a whole has no room under review. An operator settles that one by hand.

use abeds_db::Result;
use abeds_db::retail_bookings::{self, CONFIRMED, RetailBooking};
use abeds_db::retail_cancellations::{CANCEL_REVIEW, with_rooms_in_review};

use super::align::{Alignment, attempts};
use super::{Unwritten, claim, news_of, release, release_unwritten};
use crate::RetailService;
use crate::letters::tell;
use crate::wording::itinerary_of;

/// Who gives the money back in the ledger. The Go service writes the same.
const ACTOR: &str = "retail review settlement";

impl RetailService {
    /// Settles the rooms under review that have an outcome by now. A booking that cannot be settled is left for the next
    /// pass.
    pub async fn settle_reviews(&self) -> Result<()> {
        for id in with_rooms_in_review().await? {
            if let Err(error) = self.settle_review(id).await {
                tracing::error!(%error, id, "the rooms of a booking stay under review");
            }
        }
        Ok(())
    }

    async fn settle_review(&self, id: i64) -> Result<()> {
        let Some(booking) = retail_bookings::find(id).await? else {
            return Ok(());
        };
        if !self.handles_money_of(&booking) {
            return Ok(());
        }
        let known = attempts(&booking).await?;
        if let Some(room) = self.alignment(&booking, &known, true).await?.undecided {
            if !known.iter().any(|attempt| attempt.room_index == room) {
                tracing::warn!(
                    id,
                    room,
                    "the platform knows nothing of a room under review; settle it by hand"
                );
            }
            return Ok(());
        }

        let Some(booking) = claim(id, &[CANCEL_REVIEW]).await? else {
            return Ok(());
        };
        match self.settle_claimed(&booking).await {
            Ok(()) => Ok(()),
            Err(unwritten) => Err(release_unwritten(&booking, unwritten).await),
        }
    }

    async fn settle_claimed(&self, booking: &RetailBooking) -> Result<(), Unwritten> {
        let mut alignment = self.alignment(booking, &attempts(booking).await?, true).await?;
        let rooms = alignment.rooms();
        if alignment.undecided.is_some() || rooms.is_empty() {
            release(booking).await;
            return Ok(());
        }
        let Alignment {
            refunds,
            released,
            supplier_refund,
            ..
        } = &mut alignment;
        let live = RetailBooking {
            status: CONFIRMED.to_owned(),
            ..booking.clone()
        };
        let after = self
            .refund_rooms(live, refunds, released, *supplier_refund, ACTOR)
            .await?;
        tracing::info!(
            id = after.id,
            ?rooms,
            status = after.status,
            "rooms under review are settled"
        );
        // Every room was booked again, and since then an operator may have cancelled the whole booking. That leaves no
        // trace at a room.
        if refunds.is_empty() {
            self.follow_platform(itinerary_of(&after), ACTOR).await?;
        } else {
            tell(after.id, news_of(&after, refunds));
        }
        Ok(())
    }
}
