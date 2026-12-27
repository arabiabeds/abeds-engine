//! An agency moves a booking to another stay: other dates, another room, or another hotel.
//!
//! ```text
//! quote ──> new booking ──> confirmed ───> old booking cancelled
//!                 │
//!                 ├──────> on request, or no answer yet ──> both stay, until the pass finds the hotel's answer
//!                 └──────> refused ──> the old booking is as it was
//! ```
//!
//! The new stay is booked first, so the guest is never left without a room. The money follows by itself: the new booking
//! charges the chain, and the cancellation of the old one refunds it by the terms it was sold at. Until then the chain
//! has to have the credit for both.
//!
//! The new row says from its first moment that it replaces another one. Whoever takes that note cancels the old
//! booking, so it happens once, and a server that stops in between leaves it to the pass.

use std::sync::Arc;

use abeds_auth::retail::{Permission, RetailPrincipal};
use abeds_db::incidents::{self, Incident};
use abeds_db::retail_bookings::{self, CONFIRMED, Replacement, RetailBooking};
use abeds_db::{Error, Result};
use abeds_foundation::error::{ApiError, Code};
use abeds_sessionlog::{Kind, Recorder, Relation};
use laravel::db;
use serde::{Deserialize, Serialize};

use super::cancel::{CancelPage, CancelRequest, cancellable};
use super::create::{LeadGuest, NewBooking, Purchase};
use super::page::{BookingPage, platform_booking};
use crate::letters::{News, tell};
use crate::wording::itinerary_of;
use crate::{RetailService, refused, require};

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct NewStay {
    pub quote_id: String,
    /// `None` keeps those of the old booking.
    pub special_requests: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ChangePage {
    /// The new one.
    pub booking: BookingPage,
    /// How the old one was cancelled. `None` while it is not, and then the warning says what comes next.
    pub previous: Option<CancelPage>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub warning: String,
}

/// What became of the old booking.
enum Old {
    Cancelled(Box<CancelPage>),
    /// The new booking has no answer yet, or the pass is cancelling the old one.
    Waits,
    /// Why it could not be cancelled.
    Kept(String),
}

impl RetailService {
    /// Books a quote in place of a booking on credit, for the same guest. It runs to its end, also when the agent closes
    /// the page: with only half of it done, two bookings are paid.
    pub async fn change(
        self: &Arc<Self>,
        who: &RetailPrincipal,
        recorder: Option<Recorder>,
        id: i64,
        new: NewStay,
    ) -> Result<ChangePage> {
        require(who, Permission::Modify)?;
        let old = cancellable(who, id).await?;
        if old.agency_id != who.user.agency_id {
            return Err(against_the_rules("a booking is changed by the agency that made it"));
        }
        if old.is_paid_by_card() {
            let message = "a card-paid booking is changed by booking the new stay and cancelling this one";
            return Err(against_the_rules(message));
        }
        is_not_changing(&old).await?;
        let mut purchase = self.purchase(who, new.for_the_guest_of(&old), None)?;
        purchase.replaces = Some(old.id);

        let old_itinerary = itinerary_of(&old).to_owned();
        let (service, agent) = (Arc::clone(self), who.clone());
        let work = async move { service.move_to(&agent, recorder, old, purchase).await };
        let (new_id, old) = abeds_db::to_the_end(work).await??;
        let booking = self.booked_page(who, new_id).await?;
        let (previous, warning) = match old {
            Old::Cancelled(page) => (Some(*page), String::new()),
            Old::Waits => (None, still_active(booking.is_confirming, &old_itinerary)),
            Old::Kept(why) => {
                let warning = format!(
                    "the new booking was made but the previous one could not be cancelled ({why}); cancel it yourself"
                );
                (None, warning)
            }
        };
        Ok(ChangePage {
            booking,
            previous,
            warning,
        })
    }

    /// Returns the new booking, once it is made.
    async fn move_to(
        &self,
        who: &RetailPrincipal,
        recorder: Option<Recorder>,
        old: RetailBooking,
        purchase: Purchase,
    ) -> Result<(i64, Old)> {
        let id = self.reserve(who, &purchase).await?;
        self.carry_out(who, recorder.clone(), id, purchase).await?;
        if let Some(recorder) = &recorder {
            recorder.link(itinerary_of(&old), Relation::Touched).await;
            recorder.set_kind(Kind::Change).await;
        }
        let new = retail_bookings::find(id).await?;
        let new = new.ok_or_else(|| Error::msg("a new booking is not there"))?;
        if new.status != CONFIRMED || !retail_bookings::take_replacement(id).await? {
            return Ok((id, Old::Waits));
        }
        let reason = format!("changed to booking {}", itinerary_of(&new));
        let cancelled = self.give_up_old(old.id, reason, &who.actor(), recorder).await;
        Ok((
            id,
            match cancelled {
                Ok(page) => {
                    tell(id, changed_from(&old));
                    Old::Cancelled(Box::new(page))
                }
                Err(error) => {
                    tell(id, News::Made);
                    tracing::error!(%error, old = old.id, new = id, "a booking was changed and the old one is not cancelled");
                    Old::Kept(message_of(&error))
                }
            },
        ))
    }

    /// Reads the old booking again, because booking the new one can have taken minutes.
    async fn give_up_old(
        &self,
        id: i64,
        reason: String,
        actor: &str,
        recorder: Option<Recorder>,
    ) -> Result<CancelPage> {
        let old = retail_bookings::find(id).await?;
        let Some(old) = old.filter(RetailBooking::is_live) else {
            let message = "this booking cannot be cancelled in its current state";
            return Err(refused(ApiError::conflict(message)));
        };
        let request = CancelRequest {
            reason,
            ..CancelRequest::default()
        };
        // The agency gets one letter about the change, and none about this cancellation.
        let (page, _) = self.cancel_now(old, actor, recorder, request).await?;
        Ok(page)
    }

    /// Ends the changes whose new booking has its answer. It can come between a new booking and the cancellation that
    /// follows at once, and then does that itself.
    pub async fn end_changes(&self) -> Result<()> {
        for new in retail_bookings::decided_replacements().await? {
            let id = new.id;
            if let Err(error) = self.end_change(new).await {
                tracing::error!(%error, id, "a change could not be ended");
            }
        }
        Ok(())
    }

    async fn end_change(&self, new: Replacement) -> Result<()> {
        let Replacement {
            id,
            status,
            itinerary_id,
            replaces,
            user_email,
        } = new;
        let old = retail_bookings::find(replaces).await?;
        if !retail_bookings::take_replacement(id).await? {
            return Ok(());
        }
        if status != CONFIRMED {
            tracing::warn!(id, status, "a changed booking was not confirmed; the old one stays");
            return Ok(());
        }
        // Somebody cancelled it in the meantime.
        let Some(old) = old.filter(RetailBooking::is_live) else {
            return Ok(());
        };
        let reason = format!("changed to booking {itinerary_id} (confirmed)");
        let actor = format!("retail:{user_email}");
        match self.give_up_old(replaces, reason, &actor, None).await {
            Ok(_) => tell(id, changed_from(&old)),
            Err(error) => {
                tell(id, News::Made);
                tracing::error!(%error, old = replaces, new = id, "a guest has two bookings: the new one is confirmed and the old one is not cancelled");
                leave_to_operations(replaces, &itinerary_id, &message_of(&error)).await;
            }
        }
        Ok(())
    }
}

fn changed_from(old: &RetailBooking) -> News {
    News::Changed {
        replaced: itinerary_of(old).to_owned(),
    }
}

impl NewStay {
    fn for_the_guest_of(self, old: &RetailBooking) -> NewBooking {
        NewBooking {
            quote_id: self.quote_id,
            guest: LeadGuest {
                first_name: old.guest_first_name.clone(),
                last_name: old.guest_last_name.clone(),
                email: old.guest_email.clone(),
                phone: old.guest_phone.clone(),
            },
            special_requests: self.special_requests.unwrap_or_else(|| old.special_requests.clone()),
            payment_method: String::new(),
        }
    }
}

/// A booking takes part in one change at a time. When a second one replaced the old booking, the guest would have two
/// new ones. When the new booking was replaced itself, the old one would never be cancelled.
async fn is_not_changing(booking: &RetailBooking) -> Result<()> {
    let id = booking.id;
    let Some((new_id, _)) = retail_bookings::open_change_of(id).await? else {
        return Ok(());
    };
    let itinerary_id = itinerary_of(booking);
    let message = if new_id == id {
        format!(
            "booking {itinerary_id} replaces another one once the hotel confirms it; it cannot be changed until then"
        )
    } else {
        format!("booking {itinerary_id} is already being changed; it cannot be changed again until that is confirmed")
    };
    Err(refused(ApiError::conflict(message)))
}

/// What an agent reads as long as both bookings are there.
pub(crate) fn still_active(is_confirming: bool, old_itinerary: &str) -> String {
    let state = if is_confirming {
        "is being confirmed with the supplier"
    } else {
        "is awaiting the hotel's confirmation"
    };
    format!(
        "the new booking {state}; booking {old_itinerary} stays active and is cancelled automatically once the new one \
         is confirmed"
    )
}

/// Nobody reads the answer of the pass, so our operations are told. A cancellation nobody knows the outcome of is under
/// review already, and they find it there.
async fn leave_to_operations(old_id: i64, new_itinerary: &str, why: &str) {
    let old = retail_bookings::find(old_id).await;
    let old = old.unwrap_or_else(|error| {
        tracing::error!(%error, old_id, "our operations are not told about a booking that was not cancelled");
        None
    });
    let Some(old) = old.filter(RetailBooking::is_live) else {
        return;
    };
    let Some(platform) = platform_booking(&old).await else {
        return;
    };
    let why = format!("an agency changed it to {new_itinerary}; the original booking was not cancelled: {why}");
    let kind = Incident::ReplacedNotCancelled;
    let told = db::transaction(async |tx| incidents::open(tx, &platform.booking_id, kind, Some(&why)).await);
    if let Err(error) = told.await {
        tracing::error!(%error, old_id, why, "our operations are not told about a booking that was not cancelled");
    }
}

fn against_the_rules(message: &str) -> Error {
    refused(ApiError::new(Code::RuleViolation, message))
}

/// What a client may read of an error.
pub(crate) fn message_of(error: &Error) -> String {
    error.downcast_ref::<ApiError>().map_or_else(
        || "an internal error occurred".to_owned(),
        |refusal| refusal.message.clone(),
    )
}
