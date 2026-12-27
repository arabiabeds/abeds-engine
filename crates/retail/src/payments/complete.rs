//! Books what an open payment is for.

use std::sync::Arc;

use abeds_auth::retail::RetailPrincipal;
use abeds_db::retail_payments::{self, COMPLETING, OPEN, Payment};
use abeds_db::{Error, Result};
use abeds_foundation::error::{ApiError, Code};
use abeds_payments::{Status, to_minor};
use abeds_sessionlog::Recorder;

use super::{Waiting, closed, note, note_refusal, noted, own_payment, refusal};
use crate::bookings::{BookingPage, CardPurchase, Purchase};
use crate::{RetailService, no_such, refused};

impl RetailService {
    /// Books with a payment whose cards are all held, and takes the money once the supplier has accepted. It runs to its
    /// end, also when the agent closes the page.
    ///
    /// While a card is not held the payment stays open, so that the agent can put it right.
    pub async fn complete_payment(
        self: &Arc<Self>,
        who: &RetailPrincipal,
        recorder: Option<Recorder>,
        id: &str,
    ) -> Result<BookingPage> {
        self.cards()?;
        own_payment(who, id).await?;
        let (service, agent, payment_id) = (Arc::clone(self), who.clone(), id.to_owned());
        let work = async move { service.complete(&agent, recorder, &payment_id).await };
        let booking_id = abeds_db::to_the_end(work).await??;
        self.booked_page(who, booking_id).await
    }

    async fn complete(&self, who: &RetailPrincipal, recorder: Option<Recorder>, id: &str) -> Result<i64> {
        // A double click must not book twice.
        if !retail_payments::advance(id, &[OPEN], COMPLETING, None).await? {
            return Err(closed("this payment is already being completed or is closed"));
        }
        // Read after that: until then a card could still be given.
        let payment = retail_payments::find(id).await?.ok_or_else(|| no_such("payment"))?;
        self.check_holds(&payment).await?;
        let Some(purchase) = self.take_purchase(who, id) else {
            self.give_up(id, "the quote expired before the payment completed").await;
            let message = "the price hold expired before the payment completed; the cards were released -- quote the \
                           rate again";
            return Err(refused(ApiError::not_found(message)));
        };
        let booking_id = match self.reserve(who, &purchase).await {
            Ok(booking_id) => booking_id,
            Err(error) => return Err(self.not_reserved(id, error).await),
        };
        self.carry_out(who, recorder, booking_id, purchase).await?;
        Ok(booking_id)
    }

    /// Every card has to be held for exactly what it pays, and nobody may warn of it.
    async fn check_holds(&self, payment: &Payment) -> Result<()> {
        let gateway = &self.cards()?.gateway;
        for part in &payment.parts {
            let card = match gateway.find(&part.gateway_ref).await {
                Ok(card) => card,
                Err(error) => {
                    reopen(&payment.id).await;
                    return Err(refused(refusal("the card payment could not be checked", error)));
                }
            };
            note(&card).await;
            if let Some(refusal) = &card.refusal {
                note_refusal(&part.gateway_ref, refusal).await;
                if refusal.is_flagged {
                    let reason = format!("card {} was flagged by the provider's risk checks", part.seq);
                    self.give_up(&payment.id, &reason).await;
                    let message = "the card was declined: flagged by the risk checks; the cards were released and \
                                   nothing was charged";
                    return Err(refused(ApiError::new(Code::RuleViolation, message)));
                }
            }
            if card.status != Status::Held || card.amount != to_minor(part.amount, &part.currency) {
                reopen(&payment.id).await;
                let message = format!("card {} is not authorised yet", part.seq);
                return Err(refused(
                    ApiError::conflict(message)
                        .with_detail("part", &part.seq)
                        .with_detail("status", &card.status.as_str()),
                ));
            }
        }
        Ok(())
    }

    /// Takes the quote that the payment was opened for. `None` when it is not here any more.
    fn take_purchase(&self, who: &RetailPrincipal, id: &str) -> Option<Purchase> {
        let (owner, now) = (who.user.id.to_string(), (self.clock)());
        let waiting = &self.cards.as_ref()?.open;
        let Waiting {
            quote_id,
            guest,
            requests,
            charge,
        } = waiting.get(id, &owner, now)?;
        let quote = self.quotes.take(&quote_id, &owner, now, |_| Ok::<_, ()>(()))?.ok()?;
        waiting.remove(id);
        Some(Purchase {
            quote,
            guest,
            requests,
            card: Some(CardPurchase {
                payment_id: id.to_owned(),
                charge,
            }),
            replaces: None,
            is_change: false,
            operator: None,
        })
    }

    /// Nothing was booked and nobody was asked to. Returns what the agent reads.
    async fn not_reserved(&self, id: &str, error: Error) -> Error {
        if let Some(refusal) = error.downcast_ref::<ApiError>() {
            self.give_up(id, &refusal.message).await;
            return error;
        }
        tracing::error!(%error, payment_id = id, "a booking that is paid by card cannot be reserved");
        self.give_up(id, "the booking could not be recorded").await;
        let message = "the booking could not be recorded; the cards were released and nothing was charged";
        refused(ApiError::new(Code::Internal, message))
    }
}

async fn reopen(id: &str) {
    noted(retail_payments::advance(id, &[COMPLETING], OPEN, None).await);
}
