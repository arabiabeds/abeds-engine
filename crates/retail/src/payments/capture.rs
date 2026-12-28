//! Takes the money of the cards, and finds out whether it was taken.
//!
//! A provider can accept a capture and carry it out later. Until it tells, the card is `processing` and the payment
//! stays `completing` with its booking. Whoever learns the answer first writes it down, and with the last one the
//! payment ends:
//!
//! ```text
//! the answer to the capture      mostly
//! a notice of the provider       some seconds or hours later
//! the pass every five minutes    when no notice came
//! a refund                       when the booking is cancelled before all that
//! ```
//!
//! The booking stands whatever comes of it, because the supplier has accepted. A card that was not charged after all is
//! an error in the log, and somebody has to collect the money.

use abeds_db::Result;
use abeds_db::retail_bookings::{self, CANCELLED, CONFIRMED, FAILED, ON_REQUEST};
use abeds_db::retail_payments::{self, CAPTURE_FAILED, COMPLETED, COMPLETING, Interrupted, Part, Payment};
use abeds_foundation::error::ApiError;
use abeds_payments::{Capture, Card, Change, Decline, Notice, Status, from_minor, to_minor};
use jiff::SignedDuration;
use laravel::http::HeaderMap;

use super::{ABANDONED_AFTER, note_refusal, noted};
use crate::{RetailService, refused};

/// Whoever was completing a payment has ended long before.
const LOST_AFTER: SignedDuration = SignedDuration::from_mins(10);

/// A provider that has not answered by then may never do so.
const OVERDUE_AFTER: SignedDuration = SignedDuration::from_hours(24);

impl RetailService {
    /// Takes the money of every card of a payment, for a booking that its supplier has accepted. Doing it twice charges
    /// once, because the provider knows the keys.
    pub(crate) async fn capture(&self, payment_id: &str, booking_id: i64) {
        let payment = retail_payments::find(payment_id).await;
        let (Some(cards), Ok(Some(payment))) = (&self.cards, &payment) else {
            tracing::error!(
                payment_id,
                booking_id,
                ?payment,
                "a booking is made and its cards cannot be charged"
            );
            return;
        };
        for part in payment.parts.iter().filter(|part| !part.is_captured()) {
            // Before it is asked for, so that a notice which comes before the answer finds something to end.
            noted(retail_payments::set_status(&part.gateway_ref, Status::Processing.as_str(), "", "").await);
            let amount = to_minor(part.amount, &part.currency);
            let key = format!("{payment_id}-capture-{}", part.seq);
            match cards.gateway.capture(&part.gateway_ref, amount, &key).await {
                Ok(Capture::Taken(card)) => {
                    taken(part, &card).await;
                }
                Ok(Capture::Pending) => {
                    let gateway_ref = &part.gateway_ref;
                    tracing::info!(payment_id, gateway_ref, booking_id, "the provider will charge a card");
                }
                Ok(Capture::Refused { decline, is_held }) => not_taken(payment, part, &decline, is_held).await,
                Err(error) => {
                    tracing::error!(%error, payment_id, booking_id, "a provider did not say whether it charged a card");
                    not_taken(payment, part, &Decline::default(), true).await;
                }
            }
        }
        noted(retail_payments::set_booking(payment_id, booking_id).await);
        noted(end(payment_id).await);
    }

    /// Asks the provider about every card whose capture is in flight. Returns the payment as it is then.
    pub(super) async fn settle_captures(&self, payment: Payment) -> Result<Payment> {
        let Some(cards) = &self.cards else {
            return Ok(payment);
        };
        if !payment.parts.iter().any(Part::is_in_flight) {
            return Ok(payment);
        }
        for part in payment.parts.iter().filter(|part| part.is_in_flight()) {
            match cards.gateway.captured(&part.gateway_ref).await {
                Ok(Capture::Taken(card)) => taken_late(&payment, part, &card).await,
                Ok(Capture::Pending) => {}
                Ok(Capture::Refused { decline, is_held }) => not_taken(&payment, part, &decline, is_held).await,
                Err(error) => {
                    let (payment_id, gateway_ref) = (&payment.id, &part.gateway_ref);
                    tracing::warn!(%error, payment_id, gateway_ref, "nobody knows yet whether a card was charged");
                }
            }
        }
        end(&payment.id).await?;
        Ok(retail_payments::find(&payment.id).await?.unwrap_or(payment))
    }

    /// Reads what the provider tells without being asked. Nothing depends on it, it only makes things known sooner. The
    /// same notice can come twice, and an old one late.
    pub async fn payment_notice(&self, headers: &HeaderMap, body: &[u8]) -> Result<()> {
        let Some(cards) = &self.cards else {
            let message = "no payment gateway is configured";
            return Err(refused(ApiError::not_found(message)));
        };
        let notice = cards.gateway.notice(headers, body, (self.clock)());
        let notice = notice.map_err(|_| refused(ApiError::unauthorized("webhook signature does not verify")))?;
        let payment = retail_payments::of_card(&notice.card).await?;
        let Some(payment) = &payment else {
            return Ok(());
        };
        if let Some(part) = payment.parts.iter().find(|part| part.gateway_ref == notice.card) {
            apply(payment, part, &notice).await?;
        }
        Ok(())
    }

    /// Goes on with the payments that nobody else goes on with. One that fails does not hold up the others.
    pub async fn look_after_payments(&self) -> Result<()> {
        if self.cards.is_none() {
            return Ok(());
        }
        let now = (self.clock)();
        for id in retail_payments::abandoned(now - ABANDONED_AFTER).await? {
            noted(self.abandon(&id).await);
        }
        for interrupted in retail_payments::interrupted(now - LOST_AFTER).await? {
            self.resume(interrupted).await;
        }
        for id in retail_payments::awaiting_capture().await? {
            noted(self.settle_payment(&id).await);
        }
        Ok(())
    }

    /// The server stopped between two steps of a payment.
    async fn resume(&self, interrupted: Interrupted) {
        tracing::warn!(?interrupted, "a payment was left behind while it was completed");
        let Interrupted {
            id,
            booking_id,
            booking_status,
        } = interrupted;
        match (booking_id, booking_status.as_deref()) {
            (None, _) | (_, Some(FAILED)) => self.give_up(&id, "the booking was not made").await,
            (Some(booking_id), Some(CONFIRMED | ON_REQUEST)) => self.capture(&id, booking_id).await,
            // Somebody is cancelling it, or has. What the cards owe is not known here.
            _ => tracing::error!(
                id,
                booking_id,
                "a cancelled booking was never charged; look at its cards"
            ),
        }
    }

    async fn settle_payment(&self, id: &str) -> Result<()> {
        let Some(payment) = retail_payments::find(id).await? else {
            return Ok(());
        };
        let opened_at = payment.created_at;
        let payment = self.settle_captures(payment).await?;
        // Every card has its answer, and only the last step was lost.
        end(id).await?;
        let is_waiting = payment.parts.iter().any(Part::is_in_flight);
        if is_waiting && (self.clock)().duration_since(opened_at) > OVERDUE_AFTER {
            tracing::warn!(id, %opened_at, "a provider has not charged a card for a day; look at it there");
        }
        Ok(())
    }
}

/// Ends a payment once there is an answer about every card. One that failed can still be completed.
async fn end(id: &str) -> Result<()> {
    let payment = retail_payments::find(id).await?;
    let Some(payment) = payment.filter(|payment| payment.booking_id.is_some()) else {
        return Ok(());
    };
    if payment.parts.iter().any(Part::is_in_flight) {
        return Ok(());
    }
    let (from, to): (&[&str], &str) = if payment.parts.iter().all(Part::is_captured) {
        (&[COMPLETING, CAPTURE_FAILED], COMPLETED)
    } else {
        (&[COMPLETING], CAPTURE_FAILED)
    };
    retail_payments::advance(id, from, to, None).await?;
    Ok(())
}

/// `true` when nobody has written it down before.
async fn taken(part: &Part, card: &Card) -> bool {
    let amount = match card.amount {
        0 => part.amount,
        amount => from_minor(amount, &part.currency),
    };
    let gateway_ref = &part.gateway_ref;
    let written = retail_payments::captured(gateway_ref, amount, &card.brand, &card.last4).await;
    written.unwrap_or_else(|error| {
        tracing::error!(%error, gateway_ref, amount, "a card was charged and that is not written down");
        false
    })
}

/// A booking that was cancelled before could not refund this card.
async fn taken_late(payment: &Payment, part: &Part, card: &Card) {
    if !taken(part, card).await {
        return;
    }
    let (id, gateway_ref) = (&payment.id, &part.gateway_ref);
    tracing::info!(id, gateway_ref, payment.booking_id, "a card was charged");
    let Some(booking_id) = payment.booking_id else {
        return;
    };
    let booking = retail_bookings::find(booking_id).await;
    if matches!(booking, Ok(Some(booking)) if booking.status == CANCELLED) {
        tracing::error!(
            id,
            gateway_ref,
            booking_id,
            "a card was charged after its booking was cancelled; refund at the provider what the cancellation gives back"
        );
    }
}

/// Says so only once, whoever learns it.
async fn not_taken(payment: &Payment, part: &Part, decline: &Decline, is_held: bool) {
    let status = if is_held { Status::Held } else { Status::Canceled };
    let gateway_ref = &part.gateway_ref;
    let Decline { message, code, .. } = decline;
    let written = retail_payments::not_captured(gateway_ref, status.as_str(), code, message).await;
    if !matches!(written, Ok(false)) {
        let id = &payment.id;
        tracing::error!(
            id,
            gateway_ref,
            ?decline,
            ?written,
            "a booking stands and its card was not charged; collect it"
        );
    }
}

/// Money that was taken is never undone by a notice.
async fn apply(payment: &Payment, part: &Part, notice: &Notice) -> Result<()> {
    let is_completing = payment.status == COMPLETING;
    match &notice.change {
        Some(Change::Captured(amount)) => {
            let card = Card {
                amount: *amount,
                ..Card::default()
            };
            taken_late(payment, part, &card).await;
            return end(&payment.id).await;
        }
        Some(Change::CaptureRefused(decline)) => {
            not_taken(payment, part, decline, true).await;
            return end(&payment.id).await;
        }
        Some(Change::Became(Status::Canceled)) if is_completing && part.is_in_flight() => {
            let decline = Decline {
                message: "the hold ended before it was captured".to_owned(),
                code: notice.kind.clone(),
                is_flagged: false,
            };
            not_taken(payment, part, &decline, false).await;
            return end(&payment.id).await;
        }
        _ if part.is_captured() => return Ok(()),
        Some(Change::Became(status)) => {
            retail_payments::set_status(&part.gateway_ref, status.as_str(), "", "").await?;
        }
        None => {}
    }
    if let Some(refusal) = &notice.refusal {
        note_refusal(&part.gateway_ref, refusal).await;
        tracing::warn!(payment.id, ?notice, "a provider refused a card, or warns of it");
    }
    Ok(())
}
