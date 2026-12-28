//! One of our operators cancelled at the platform what an agency had booked.
//!
//! The agency was not asked, and its booking would stay confirmed and charged for good. So it follows right after:
//!
//! ```text
//! no single room was ever cancelled   the platform repeats what it gave back, and every level gets its part of that
//! some were                           every room for itself, as in `align`
//! ```
//!
//! The agency gets back what its own cancellation at that moment would have given it.

use std::sync::Arc;

use abeds_auth::retail::commerce_tenant;
use abeds_booking::{Buyer, SupplierRefund};
use abeds_db::operator_actions::{Action, OperatorAction};
use abeds_db::retail_bookings::{self, CANCELLED, CONFIRMED, ON_REQUEST, RetailBooking};
use abeds_db::retail_cancellations::{CANCEL_REVIEW, CANCELLING, PlatformSide, platform_side, take_over};
use abeds_db::room_cancellations::last_attempts;
use abeds_db::{Error, Result};
use abeds_foundation::error::ApiError;
use abeds_search::round2;

use super::align::{self, attempts, went_by_room};
use super::money::paid_by_card;
use super::{Unwritten, claim, news_of, release, release_unwritten};
use crate::letters::{News, tell};
use crate::on_behalf::ON_BEHALF;
use crate::{RetailService, refused};

const REASON: &str = "platform cancellation followed by retail";

/// The status of a cancelled booking at the platform.
const PLATFORM_CANCELLED: &str = "CANCELLED";

/// What became of an agency's booking after a cancellation at the platform.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Settlement {
    /// Everything that is cancelled is refunded, now or before.
    Settled,
    /// Something is not refunded: the platform does not know the end yet, or it did not work. It can be tried again.
    Pending,
    /// The agency's own cancellation is under review.
    Review,
}

impl Settlement {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Settled => "settled",
            Self::Pending => "pending",
            Self::Review => "review",
        }
    }
}

/// What the platform has cancelled of a booking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Progress {
    Nothing,
    /// The whole booking is being cancelled.
    UnderWay,
    Whole,
    /// Room by room. `has_ended` when at least one room is gone for good.
    ByRoom {
        has_ended: bool,
    },
}

impl RetailService {
    /// Refunds the agency for what an operator cancelled of its booking, and records who that was. `None` when no agency
    /// made the booking, and when nothing of it is cancelled.
    ///
    /// It never fails, because the platform has cancelled already. It runs to its end, also when the operator closes the
    /// page. Doing it twice refunds once.
    pub async fn follow_operator(self: &Arc<Self>, cancellation: OperatorAction) -> Option<Settlement> {
        let (service, itinerary_id) = (Arc::clone(self), cancellation.itinerary_id.clone());
        let work = async move {
            let followed = service.follow_platform(&cancellation.itinerary_id, ON_BEHALF).await;
            let settlement = followed.unwrap_or_else(|error| {
                tracing::error!(%error, ?cancellation, "an operator cancelled for an agency, and it is not refunded");
                Some(Settlement::Pending)
            });
            if settlement.is_some()
                && let Err(error) = cancellation.record().await
            {
                tracing::error!(%error, ?cancellation, "only this line says which operator cancelled for an agency");
            }
            settlement
        };
        abeds_db::to_the_end(work).await.unwrap_or_else(|error| {
            tracing::error!(%error, itinerary_id, "following a cancellation has stopped");
            Some(Settlement::Pending)
        })
    }

    /// Has an agency refunded for what is cancelled at the platform, after that did not work the first time. Unlike the
    /// operator who cancelled, the one who asks for this is told why nothing can be done.
    ///
    /// It also goes on with a cancellation of the whole booking that a crash has left behind. The cards remember what they
    /// got back, so nothing is paid out twice. With single rooms that cannot be told, and such a booking stays as it is.
    pub async fn retry_settlement(self: &Arc<Self>, itinerary_id: &str, operator: &str) -> Result<Settlement> {
        let (service, action) = (
            Arc::clone(self),
            OperatorAction {
                action: Action::RetrySettlement,
                itinerary_id: itinerary_id.to_owned(),
                operator: operator.to_owned(),
                rooms: Vec::new(),
            },
        );
        let work = async move {
            let itinerary_id = &action.itinerary_id;
            let Some(side) = platform_side(itinerary_id).await? else {
                let message = format!("no retail booking is behind itinerary {itinerary_id}");
                return Err(refused(ApiError::not_found(message)));
            };
            let progress = progress(&side, itinerary_id).await?;
            let is_too_early = match progress {
                Progress::Nothing | Progress::UnderWay => "the platform booking is not cancelled",
                Progress::ByRoom { has_ended: false } => "the platform has not cancelled any room of this booking",
                Progress::Whole | Progress::ByRoom { has_ended: true } => "",
            };
            if !is_too_early.is_empty() {
                let message = format!("{is_too_early} with a final outcome yet; nothing was settled");
                return Err(refused(ApiError::conflict(message)));
            }
            let is_left_behind = progress == Progress::Whole && side.status == CANCELLING;
            let settled = service
                .settle_agency(side, progress, itinerary_id, ON_BEHALF, is_left_behind)
                .await;
            let settled = settled.unwrap_or_else(|error| {
                tracing::error!(%error, itinerary_id, "an agency is still not refunded");
                Settlement::Pending
            });
            if let Err(error) = action.record().await {
                tracing::error!(%error, ?action, "only this line says who had an agency refunded again");
            }
            Ok(settled)
        };
        abeds_db::to_the_end(work).await?
    }

    /// `None` when no agency made the booking, and when nothing of it is cancelled.
    pub(super) async fn follow_platform(&self, itinerary_id: &str, actor: &str) -> Result<Option<Settlement>> {
        let Some(side) = platform_side(itinerary_id).await? else {
            return Ok(None);
        };
        match progress(&side, itinerary_id).await? {
            Progress::Nothing => Ok(None),
            Progress::UnderWay => Ok(Some(Settlement::Pending)),
            progress => self
                .settle_agency(side, progress, itinerary_id, actor, false)
                .await
                .map(Some),
        }
    }

    /// Refunds the agency for what is gone. `is_left_behind` when an earlier attempt broke off and may be taken over.
    async fn settle_agency(
        &self,
        side: PlatformSide,
        progress: Progress,
        itinerary_id: &str,
        actor: &str,
        is_left_behind: bool,
    ) -> Result<Settlement> {
        match &*side.status {
            CANCELLED => return Ok(Settlement::Settled),
            CANCEL_REVIEW => return Ok(Settlement::Review),
            _ => {}
        }
        let claimed = match is_left_behind {
            true => take_over(side.id).await?,
            false => claim(side.id, &[CONFIRMED, ON_REQUEST]).await?,
        };
        let Some(booking) = claimed else {
            // Somebody else is at it, or has just been.
            let booking = retail_bookings::find(side.id).await?;
            let is_over = booking.is_some_and(|booking| booking.status == CANCELLED);
            return Ok(match is_over {
                true => Settlement::Settled,
                false => Settlement::Pending,
            });
        };
        let is_by_room = matches!(progress, Progress::ByRoom { .. });
        let is_gone = side.platform_status.eq_ignore_ascii_case(PLATFORM_CANCELLED);
        let has_room_state = booking.rooms.iter().any(|room| !room.status.is_empty());
        let followed = if !self.handles_money_of(&booking) {
            Err(Error::msg("the booking was paid by card, and there is no card provider").into())
        } else if is_by_room && booking.rooms.len() > 1 {
            self.follow_rooms(&booking, actor).await
        } else if is_gone && !has_room_state {
            self.follow_whole(&booking, side, actor).await
        } else {
            let message = "the rooms of the booking do not fit to those that were cancelled";
            Err(Error::msg(message).into())
        };
        let followed = match followed {
            Ok(settlement) => Ok(settlement),
            Err(unwritten) => Err(release_unwritten(&booking, unwritten).await),
        };
        let id = booking.id;
        tracing::warn!(
            id,
            itinerary_id,
            ?followed,
            "a booking follows its cancellation at the platform"
        );
        followed
    }

    async fn follow_rooms(&self, booking: &RetailBooking, actor: &str) -> Result<Settlement, Unwritten> {
        // Read again, because an attempt can have ended before the claim.
        let mut alignment = self.alignment(booking, &attempts(booking).await?, false).await?;
        if alignment.refunds.is_empty() {
            release(booking).await;
        } else {
            let supplier = alignment.supplier_refund;
            let refunds = &mut alignment.refunds;
            let after = self
                .refund_rooms(booking.clone(), refunds, &[], supplier, actor)
                .await?;
            tell(booking.id, news_of(&after, refunds));
        }
        Ok(match alignment.is_waiting {
            true => Settlement::Pending,
            false => Settlement::Settled,
        })
    }

    /// The platform is asked as the agency, which also proves that the booking is the agency's. It asks no supplier,
    /// because the booking is cancelled already.
    async fn follow_whole(
        &self,
        booking: &RetailBooking,
        side: PlatformSide,
        actor: &str,
    ) -> Result<Settlement, Unwritten> {
        let itinerary_id = booking.itinerary_id.as_deref().unwrap_or_default();
        let buyer = Buyer::agency(commerce_tenant(booking.agency_id), None);
        let cancelled = self.bookings.cancel(&buyer, itinerary_id, &[], REASON).await;
        let cancelled = cancelled.map_err(Error::from)?;
        if cancelled.status != PLATFORM_CANCELLED {
            return Err(Error::msg("the platform's booking is not cancelled").into());
        }
        let stated = side.supplier_refund.map(|amount| SupplierRefund {
            amount,
            currency: side.supplier_currency,
        });
        let supplier_refund = stated.or(cancelled.supplier_refund.clone());
        let earlier = self.refunded_to_cards(booking).await?;
        let refunded = self.refund_whole(
            booking,
            cancelled.share(),
            side.cancelled_at,
            supplier_refund,
            Some(earlier),
            actor,
        );
        let (_, card_share) = refunded.await?;
        let refunded_to_cards = Some(round2(paid_by_card(booking) * card_share));
        tell(booking.id, News::Cancelled { refunded_to_cards });
        Ok(Settlement::Settled)
    }
}

async fn progress(side: &PlatformSide, itinerary_id: &str) -> Result<Progress> {
    let attempts = last_attempts(&commerce_tenant(side.agency_id), itinerary_id).await?;
    if went_by_room(&attempts) {
        let has_ended = attempts.iter().any(|attempt| attempt.status == align::CANCELLED);
        return Ok(Progress::ByRoom { has_ended });
    }
    let is_gone = side.platform_status.eq_ignore_ascii_case(PLATFORM_CANCELLED);
    Ok(match (is_gone, side.is_claimed) {
        (true, false) => Progress::Whole,
        (false, false) => Progress::Nothing,
        (_, true) => Progress::UnderWay,
    })
}
