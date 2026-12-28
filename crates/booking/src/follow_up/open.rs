//! Creates whose answer never came.
//!
//! The client was told to ask again, so nothing is decided yet. The supplier's library looked the booking up
//! once itself; two more lookups follow, and the last one is decisive: what the supplier does not have by then
//! does not exist.
//!
//! | The supplier | The attempt |
//! | --- | --- |
//! | has a booking | becomes that booking, and the client is told |
//! | has one that is none any more | fails |
//! | has none | is looked up again, or fails when the lookup was decisive |
//! | does not answer | is looked up again, or fails and is left to our operations |

use abeds_db::creates::{self, Check, Failed, Outcome, StoredReference};
use abeds_db::follow_ups::{self, Found, Unsettled};
use abeds_sessionlog::store::Store;
use abeds_sessionlog::{Recorder, Relation, SessionId};
use abeds_supplier::{Price, Snapshot, Status};
use futures_util::future::join_all;
use jiff::{SignedDuration, Timestamp};
use laravel::db;
use serde_json::json;

use super::{BATCH, NoAnswer};
use crate::BookingService;
use crate::live::{document, judge, object};
use crate::price_change::{Charged, Prices};
use crate::retry::{DECISIVE_AFTER, LAST_LOOKUP, pick_up_at};

/// Longer than one lookup takes.
const LEASE_SECONDS: f64 = 60.0;
/// A lookup is never repeated sooner.
const SHORTEST_WAIT: SignedDuration = SignedDuration::from_secs(10);

/// What one lookup decides.
#[derive(Debug, PartialEq)]
enum Verdict {
    AskAgain,
    Booked,
    Failed(Outcome),
}

impl BookingService {
    /// Looks up the attempts that are due and settles what can be settled. What the supplier is asked is
    /// recorded in the session of the create.
    pub async fn follow_up_open(&self, sessions: Option<&Store>) -> laravel::Result<()> {
        let due = follow_ups::claim_open(BATCH, LEASE_SECONDS).await?;
        join_all(due.iter().map(|attempt| self.follow_up(attempt, sessions))).await;
        Ok(())
    }

    async fn follow_up(&self, attempt: &Unsettled, sessions: Option<&Store>) {
        let Unsettled {
            booking_id,
            supplier_code,
            ..
        } = attempt;
        let recorder = session_of(attempt, sessions).await;
        let answer = self.look_up(attempt).await;
        let now = (self.clock)();
        // Where nothing can be asked, waiting does not help.
        let is_decisive = is_decisive(attempt, now) || matches!(answer, Err(NoAnswer::NoReference));
        if let Some(recorder) = &recorder {
            let outcome = answer
                .as_ref()
                .map_or("failed", |snapshot| judge(snapshot.as_ref()).0.as_str());
            let meta = json!({
                "booking_id": booking_id,
                "retrieve": attempt.lookups + 1,
                "outcome": outcome,
                "decisive": is_decisive,
            });
            recorder.note("create.follow_up", object(meta)).await;
        }

        let settled = match (verdict(&answer, is_decisive), answer) {
            (Verdict::AskAgain, _) => self.ask_again(attempt, now).await,
            (Verdict::Booked, Ok(Some(snapshot))) => self.found(attempt, &snapshot, recorder.as_ref()).await,
            (Verdict::Booked, _) => unreachable!("only a snapshot is a booking"),
            (Verdict::Failed(outcome), answer) => {
                let word = answer.as_ref().ok().map(|snapshot| judge(snapshot.as_ref()).1);
                let word = word.unwrap_or_default();
                let reason = match (outcome, answer) {
                    (Outcome::Dead, _) => {
                        format!("the supplier holds the booking in a final state that is not a booking: {word}")
                    }
                    (Outcome::Unknown, Err(error)) => format!(
                        "the supplier's answer to the create was unknown and {} retrieves could not tell whether it \
                         booked (last: {error}); look it up at the supplier by lookup key {:?} (idempotency key {}), \
                         never create it again",
                        attempt.lookups + 1,
                        attempt.lookup_key.as_deref().unwrap_or_default(),
                        attempt.idempotency_key.as_deref().unwrap_or_default(),
                    ),
                    _ => {
                        "the supplier's answer to the create was unknown and a retrieve 1m30s after it found no booking"
                            .to_owned()
                    }
                };
                let known = StoredReference {
                    id: attempt.reference_id.as_deref(),
                    ..Default::default()
                };
                self.give_up(attempt, outcome, word, &reason, known).await
            }
        };
        if let Err(error) = settled {
            tracing::error!(%error, booking_id, supplier_code, "an open attempt was not settled; it is looked up again");
        }
        if let Some(recorder) = recorder {
            recorder.finish(true).await;
        }
    }

    async fn ask_again(&self, attempt: &Unsettled, now: Timestamp) -> laravel::Result<()> {
        let at = next_look_at(attempt, now);
        let is_open = db::transaction(async |tx| follow_ups::ask_again(tx, &attempt.booking_id, at).await).await?;
        if !is_open {
            tracing::warn!(booking_id = attempt.booking_id, "somebody else settled an open attempt");
        }
        Ok(())
    }

    /// The supplier has the booking. When it cannot be written down the client is told that there is none, and
    /// our operations settle that with the supplier.
    async fn found(
        &self,
        attempt: &Unsettled,
        snapshot: &Snapshot,
        recorder: Option<&Recorder>,
    ) -> laravel::Result<()> {
        let Unsettled {
            booking_id,
            itinerary_id,
            supplier_code,
            ..
        } = attempt;
        let word = judge(Some(snapshot)).1;
        let reference = &snapshot.reference;
        let stored = self.stored_reference(reference);
        if reference.id.is_none() || reference.state.is_empty() {
            let reason = "the supplier holds the booking but answered no reference it can be recorded by";
            return self.give_up(attempt, Outcome::Exists, word, reason, stored).await;
        }
        let gone = "the supplier holds the booking but it could not be recorded: its hold or booking row changed \
                    during the follow-up";
        let Some(held) = follow_ups::prices_of(booking_id).await? else {
            return self.give_up(attempt, Outcome::Exists, word, gone, stored).await;
        };
        let prices = Prices {
            supplier_code,
            currency: &held.currency,
            total: held.total,
            most: held.most.unwrap_or(held.total),
            searched_total: held.searched_total,
            supplier_total: held.supplier_total,
        };
        let price = Price {
            amount: snapshot.total_amount,
            currency: snapshot.currency.clone(),
        };
        let charged = Charged::of(&prices, held.confirmed, Some(&price));
        let status = match snapshot.status {
            Status::Confirmed => "CONFIRMED",
            _ => "PENDING",
        };
        let hotel_confirmation_number = snapshot.hotel_confirmation_number.as_deref().unwrap_or_default();
        let found = Found {
            status,
            supplier_status: &word,
            reference: stored.clone(),
            hotel_confirmation_number: hotel_confirmation_number.trim(),
            supplier_amount: charged.amount,
            price_change: &document(&charged.change),
            dispute: charged.dispute,
        };
        let is_booked = db::transaction(async |tx| {
            if !follow_ups::book(tx, attempt, &found).await? {
                return Ok(false);
            }
            // The client never saw the attempt, so this is news.
            self.tell_now(tx, "booking.created", itinerary_id).await?;
            Ok(true)
        });
        if !is_booked.await? {
            return self.give_up(attempt, Outcome::Exists, word.clone(), gone, stored).await;
        }
        tracing::info!(
            booking_id,
            supplier_code,
            status,
            "an open attempt was found at its supplier"
        );
        if let Some(dispute) = &found.dispute {
            self.price_dispute_opened(
                itinerary_id,
                booking_id,
                supplier_code,
                reference.id.as_deref(),
                dispute,
            );
        }
        if let Some(recorder) = recorder {
            recorder.link(itinerary_id, Relation::Created).await;
        }
        Ok(())
    }

    /// Fails the attempt. `reference` is what the supplier has answered now, or what it is known by, for whoever
    /// has to look at it. As long as the supplier can have a booking, the reserved credit is not given back.
    async fn give_up(
        &self,
        attempt: &Unsettled,
        outcome: Outcome,
        supplier_status: String,
        reason: &str,
        reference: StoredReference<'_>,
    ) -> laravel::Result<()> {
        let booking_id = &attempt.booking_id;
        let failed = Failed {
            hold_id: attempt.hold_id,
            booking_id,
            supplier_code: &attempt.supplier_code,
            idempotency_key: attempt.idempotency_key.as_deref(),
            reason,
            reference,
            check: match outcome {
                // The client has waited long enough. We go on asking, for our operations.
                Outcome::Unknown => Check::StillUnknown,
                outcome => Check::Done {
                    outcome,
                    supplier_status,
                    was_asked: false,
                },
            },
        };
        db::transaction(async |tx| {
            follow_ups::count_lookup(tx, booking_id).await?;
            creates::fail(tx, &failed).await?;
            if matches!(outcome, Outcome::Absent | Outcome::Dead) {
                follow_ups::free_credit(tx, booking_id).await?;
            }
            Ok(())
        })
        .await?;
        let outcome = outcome.as_str();
        tracing::warn!(
            booking_id,
            supplier = attempt.supplier_code,
            outcome,
            reason,
            "an open attempt has failed"
        );
        Ok(())
    }
}

/// The step in the log goes on where the create ended.
async fn session_of(attempt: &Unsettled, sessions: Option<&Store>) -> Option<Recorder> {
    let id = attempt.session_id.as_deref().and_then(SessionId::parse)?;
    match Recorder::resume(sessions?.clone(), &id).await {
        Ok(recorder) => recorder,
        Err(error) => {
            tracing::error!(%error, booking_id = attempt.booking_id, "the session of an attempt cannot be continued");
            None
        }
    }
}

fn verdict(answer: &Result<Option<Snapshot>, NoAnswer>, is_decisive: bool) -> Verdict {
    match answer.as_ref().map(|snapshot| judge(snapshot.as_ref()).0) {
        Ok(Outcome::Exists) => Verdict::Booked,
        Ok(Outcome::Dead) => Verdict::Failed(Outcome::Dead),
        _ if !is_decisive => Verdict::AskAgain,
        Ok(outcome) => Verdict::Failed(outcome),
        Err(_) => Verdict::Failed(Outcome::Unknown),
    }
}

/// Whether a booking the supplier does not have now does not exist.
fn is_decisive(attempt: &Unsettled, now: Timestamp) -> bool {
    match attempt.unknown_since {
        Some(at) => now >= at + DECISIVE_AFTER,
        // The process died during the create, which can have gone on for as long as any.
        None => now >= pick_up_at(attempt.created_at),
    }
}

fn next_look_at(attempt: &Unsettled, now: Timestamp) -> Timestamp {
    match attempt.unknown_since {
        Some(at) => (at + LAST_LOOKUP).max(now + SHORTEST_WAIT),
        None => pick_up_at(attempt.created_at),
    }
}
