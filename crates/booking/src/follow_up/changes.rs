//! Changes whose new booking the hotel had to confirm first.
//!
//! | The new booking | The change |
//! | --- | --- |
//! | still waits | waits |
//! | is confirmed | the old booking is cancelled, and the change is complete |
//! | was cancelled, or never came about | fails; the old booking is as it was |
//!
//! The old booking can have become expensive to give up while the hotel took its time. The client agreed to
//! another price, so it is not charged that: both bookings stay, and our operations settle it.

use std::sync::Arc;

use abeds_db::booking_changes::{self, Decided, Ending, Status};
use abeds_foundation::error::ApiError;
use abeds_search::round2;
use laravel::db;

use crate::cancel::Cancelled;
use crate::change::{leave_to_operations, rooms_left};
use crate::{BookingService, Buyer, PortalUser};

/// So many changes are settled at a time, one after the other.
const BATCH: i64 = 50;
/// Who cancels the old booking when an operator made the change. The audit trail shows it.
const OURSELVES: &str = "system:change-reconciler";

impl BookingService {
    /// Settles the changes whose new booking is confirmed or gone.
    pub async fn settle_changes(self: &Arc<Self>) -> laravel::Result<()> {
        for change in booking_changes::decided(BATCH).await? {
            let settled = match &*change.new_status {
                "CONFIRMED" => self.complete_change(&change).await,
                _ => fail_change(&change).await,
            };
            if let Err(error) = settled {
                tracing::error!(%error, change_id = change.change_id, "a change was not settled");
            }
        }
        Ok(())
    }

    async fn complete_change(self: &Arc<Self>, change: &Decided) -> laravel::Result<()> {
        let Decided {
            change_id,
            old_itinerary_id,
            new_itinerary_id,
            ..
        } = change;
        if !db::transaction(async |tx| booking_changes::claim(tx, change_id).await).await? {
            return Ok(());
        }
        let mut ending = Ending {
            status: Status::Completed,
            new_itinerary_id: Some(new_itinerary_id),
            refund: None,
            penalty: None,
            error: "",
        };
        let cancelled = self
            .give_old_up(&buyer_of(change), old_itinerary_id, new_itinerary_id)
            .await;
        let problem = match cancelled {
            Ok(cancelled) => {
                ending.refund = Some(cancelled.refund);
                ending.penalty = change.old_total.map(|total| round2(total - cancelled.refund).max(0.0));
                tracing::info!(change_id, old_itinerary_id, new_itinerary_id, "a change is complete");
                None
            }
            Err(problem) => Some(problem),
        };
        if let Some(problem) = &problem {
            tracing::error!(
                change_id,
                old_itinerary_id,
                new_itinerary_id,
                problem,
                "a guest has two bookings: the new stay is confirmed and the old one is not cancelled"
            );
            (ending.status, ending.error) = (Status::OldCancelUnknown, problem);
        }
        self.end_change(change_id, &ending).await;
        if let Some(problem) = &problem {
            leave_to_operations(&change.old_booking_id, change_id, new_itinerary_id, problem).await;
        }
        Ok(())
    }

    /// Cancels the old booking, or says why it is still there.
    async fn give_old_up(self: &Arc<Self>, buyer: &Buyer, old: &str, new: &str) -> Result<Cancelled, String> {
        let rooms = match self.get(buyer, old).await {
            Ok(old) => rooms_left(&old.booking),
            // The cancellation reads it again and says what is wrong.
            Err(_) => Vec::new(),
        };
        if self.guards_changes {
            let terms = self.cancel_terms(buyer, old, &rooms).await.map_err(|error| {
                format!(
                    "the original booking's cancellation cost could not be quoted ({}); it was not cancelled",
                    error.message
                )
            })?;
            if !terms.is_free() {
                return Err(format!(
                    "the original booking is no longer free to cancel (penalty {:.2} {}); it was not cancelled",
                    terms.penalty, terms.currency
                ));
            }
        }
        let reason = format!("changed to itinerary {new} (confirmed)");
        let cancelled = self.cancel(buyer, old, &rooms, &reason).await;
        cancelled.map_err(|error: ApiError| error.message)
    }
}

async fn fail_change(change: &Decided) -> laravel::Result<()> {
    let Decided {
        change_id,
        old_itinerary_id,
        new_itinerary_id,
        new_status,
        ..
    } = change;
    let status = if new_status.is_empty() { "missing" } else { new_status };
    let reason = format!(
        "the new booking {new_itinerary_id} ended {status} before it was confirmed; the original booking \
         {old_itinerary_id} stays active"
    );
    if db::transaction(async |tx| booking_changes::fail_waiting(tx, change_id, &reason).await).await? {
        tracing::warn!(change_id, reason, "a change has failed");
    }
    Ok(())
}

/// Whoever made the change also cancels the old booking.
fn buyer_of(change: &Decided) -> Buyer {
    let portal_user = change.client_id.is_none().then(|| PortalUser {
        name: OURSELVES.to_owned(),
        is_operator: false,
    });
    Buyer {
        tenant: change
            .client_id
            .clone()
            .unwrap_or_else(|| format!("portal:{OURSELVES}")),
        client_id: change.client_id.clone(),
        portal_user,
        stand_in: None,
        is_test: false,
        is_agency: false,
        recorder: None,
    }
}
