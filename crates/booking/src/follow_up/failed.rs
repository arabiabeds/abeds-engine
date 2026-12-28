//! Creates that failed for the client while the supplier may have booked.
//!
//! The client was told that there is no booking, and that stays so, whatever the supplier says now: it has
//! perhaps booked somewhere else since. A booking the supplier does have becomes an incident, and our operations
//! cancel or dispute it there.

use abeds_db::creates::Outcome;
use abeds_db::follow_ups::{self, Checked, Unsettled};
use futures_util::future::join_all;
use jiff::{SignedDuration, Timestamp};
use laravel::db;

use super::{BATCH, NoAnswer};
use crate::BookingService;
use crate::live::judge;
use crate::retry::LONGEST_CREATE;

const LEASE_SECONDS: f64 = 600.0;
/// After so many lookups without an answer somebody has to call the supplier.
const MOST_LOOKUPS: i64 = 6;
/// The wait after the first lookup. It doubles with each one.
const FIRST_WAIT: SignedDuration = SignedDuration::from_mins(1);

impl BookingService {
    /// Fails the creates that a dead process left open, and asks the suppliers about the failed ones.
    pub async fn follow_up_failed(&self) -> laravel::Result<()> {
        let after = LONGEST_CREATE.as_secs_f64();
        let abandoned = db::transaction(async |tx| follow_ups::fail_abandoned(tx, after).await).await;
        match abandoned {
            Ok(abandoned) if abandoned.is_empty() => {}
            Ok(abandoned) => tracing::warn!(?abandoned, "creates that never ended have failed"),
            // The others are asked about all the same.
            Err(error) => tracing::error!(%error, "creates that never ended could not be failed"),
        }
        let due = follow_ups::claim_failed(BATCH, LEASE_SECONDS).await?;
        join_all(due.iter().map(|attempt| self.check_failed(attempt))).await;
        Ok(())
    }

    async fn check_failed(&self, attempt: &Unsettled) {
        let Unsettled {
            booking_id,
            supplier_code,
            ..
        } = attempt;
        let checked = match self.look_up(attempt).await {
            Ok(snapshot) => {
                let (outcome, word) = judge(snapshot.as_ref());
                Checked::Known(outcome, word)
            }
            Err(NoAnswer::NoReference) => Checked::Known(Outcome::Unknown, String::new()),
            Err(error) if attempt.lookups + 1 >= MOST_LOOKUPS => Checked::Known(Outcome::Unknown, error.to_string()),
            Err(error) => {
                tracing::warn!(%error, booking_id, supplier_code, "a supplier could not say whether it has a booking");
                Checked::AskAgain {
                    at: next_check_at(attempt.lookups, (self.clock)()),
                }
            }
        };
        if let Checked::Known(outcome @ (Outcome::Exists | Outcome::Unknown), word) = &checked {
            let (outcome, reference) = (outcome.as_str(), &attempt.reference_id);
            tracing::warn!(
                booking_id,
                supplier_code,
                outcome,
                word,
                reference,
                "a failed create can have booked; an incident is open"
            );
        }
        let recorded = db::transaction(async |tx| follow_ups::record_check(tx, booking_id, &checked).await);
        match recorded.await {
            Ok(true) => {}
            Ok(false) => tracing::warn!(booking_id, "somebody else has checked a failed create"),
            Err(error) => {
                tracing::error!(%error, booking_id, ?checked, "what a supplier has for a failed create is not stored");
            }
        }
    }
}

/// `lookups` is how many were made before this one.
fn next_check_at(lookups: i64, now: Timestamp) -> Timestamp {
    now + FIRST_WAIT * 2_i32.pow(lookups.clamp(0, 10) as u32)
}
