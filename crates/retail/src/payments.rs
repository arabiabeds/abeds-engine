//! Paying a booking by card, with one card or split over several.
//!
//! ```text
//! open       a quote gets a payment, and the browser shows the form of the card provider for every card
//! complete   every card is held ──> the booking is reserved ──> the supplier books ──> the money is taken
//!                                                                      └── no ──> every hold is given free
//! capture    whether the money was really taken, which some providers tell hours later
//! refund     a cancellation gives back to the cards what the customer gets
//! ```
//!
//! That order is the whole point: nobody is charged for a booking they do not get. A card pays at every level of the
//! chain, so in the ledger the booking is paid as soon as it is charged, and it needs no credit.
//!
//! What a payment will book waits in memory, like the quote. After a restart the payment cannot be completed any more,
//! and its holds are given free.

mod capture;
mod complete;
mod open;
mod refund;

use std::sync::Arc;

use abeds_auth::retail::RetailPrincipal;
use abeds_db::retail_bookings::RetailBooking;
use abeds_db::retail_payments::{self, COMPLETING, FAILED, Part, Payment};
use abeds_db::{Error, Result};
use abeds_foundation::error::{ApiError, Code};
use abeds_foundation::shelf::Shelf;
use abeds_payments::{Card, Decline, Error as CardError, Gateway, Status};
use abeds_search::round2;
use jiff::SignedDuration;

pub use self::open::{CardPage, CardToken, NewCardPayment, PaymentOptions, PaymentPage};
pub(crate) use self::refund::CardRefund;
use crate::bookings::LeadGuest;
use crate::pricing::Price;
use crate::{RetailService, no_such, refused};

/// The agency's markup is paid back to it later. In the other mode the card is not charged for it at all.
pub(crate) const INVOICE_REFUND: &str = "invoice_refund";
const DEDUCT_AT_PAYMENT: &str = "deduct_at_payment";

/// Nobody goes on with a payment that is this old.
const ABANDONED_AFTER: SignedDuration = SignedDuration::from_mins(30);

/// How many payments can wait to be completed.
const MAX_OPEN: usize = 500;

/// Of a payment made of whole cents.
const TOLERANCE: f64 = 0.005;

const FLAGGED: &str = "flagged by the risk checks";

/// What the retail site needs to take cards.
pub(crate) struct Cards {
    gateway: Arc<dyn Gateway>,
    /// The address of the site, without a slash at its end. A bank that asks something sends the browser back to it.
    site: String,
    /// By the user who pays.
    open: Shelf<Waiting>,
}

impl Cards {
    pub fn new(gateway: Arc<dyn Gateway>, site: &str) -> Self {
        Self {
            gateway,
            site: site.trim_end_matches('/').to_owned(),
            open: Shelf::new(MAX_OPEN),
        }
    }
}

/// What an open payment will book.
#[derive(Clone)]
struct Waiting {
    quote_id: String,
    guest: LeadGuest,
    requests: String,
    charge: CardCharge,
}

/// What the cards are charged for a booking.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CardCharge {
    pub mode: &'static str,
    pub amount: f64,
    /// The agency's own markup, when the cards pay that too and we owe it to the agency.
    pub commission: f64,
}

impl CardCharge {
    /// `mode` is what the agency above has set for the one that books.
    pub fn of(mode: &str, price: &Price) -> Self {
        if mode == INVOICE_REFUND {
            return Self {
                mode: INVOICE_REFUND,
                amount: round2(price.total),
                commission: round2(price.total - price.net_total),
            };
        }
        Self {
            mode: DEDUCT_AT_PAYMENT,
            amount: round2(price.net_total),
            commission: 0.0,
        }
    }
}

impl RetailService {
    fn cards(&self) -> Result<&Cards> {
        self.cards.as_ref().ok_or_else(|| {
            let message = "card payments are not available yet";
            refused(ApiError::new(Code::NotSupported, message))
        })
    }

    /// Whether this process can take and give back the money of a booking. For one that was paid by card it needs the
    /// card provider.
    pub(crate) fn handles_money_of(&self, booking: &RetailBooking) -> bool {
        !booking.is_paid_by_card() || self.cards.is_some()
    }

    /// Ends a payment that nothing is booked with, and gives its holds free.
    pub(crate) async fn give_up(&self, payment_id: &str, reason: &str) {
        self.give_free(payment_id).await;
        noted(retail_payments::advance(payment_id, &[COMPLETING], FAILED, Some(reason)).await);
    }

    /// Gives the holds of a payment free that is not open any more. While it is, a card can still be given, and its hold
    /// would be missed here.
    async fn give_free(&self, payment_id: &str) {
        match retail_payments::find(payment_id).await {
            Ok(Some(payment)) => self.release(payment_id, &payment.parts).await,
            missing => tracing::error!(payment_id, ?missing, "the holds of a payment cannot be given free"),
        }
        if let Some(cards) = &self.cards {
            cards.open.remove(payment_id);
        }
    }

    async fn release(&self, payment_id: &str, parts: &[Part]) {
        let Some(cards) = &self.cards else { return };
        for Part { seq, gateway_ref, .. } in parts {
            let key = format!("{payment_id}-release-{seq}");
            if let Err(error) = cards.gateway.release(gateway_ref, &key).await {
                tracing::error!(%error, payment_id, gateway_ref, "a card is still held; free it at the provider");
                continue;
            }
            noted(retail_payments::set_status(gateway_ref, Status::Canceled.as_str(), "", "").await);
        }
    }
}

/// A payment of this user. Any other is answered like one that does not exist.
async fn own_payment(who: &RetailPrincipal, id: &str) -> Result<Payment> {
    let payment = retail_payments::find(id).await?;
    let payment = payment.filter(|payment| payment.user_id == who.user.id);
    payment.ok_or_else(|| no_such("payment"))
}

/// Writes down what the provider says of a card.
async fn note(card: &Card) {
    noted(retail_payments::set_status(&card.id, card.status.as_str(), &card.brand, &card.last4).await);
}

async fn note_refusal(gateway_ref: &str, refusal: &Decline) {
    let Decline {
        message,
        code,
        is_flagged,
    } = refusal;
    noted(retail_payments::set_refusal(gateway_ref, code, message, *is_flagged).await);
}

/// What a payment looks like in our database is for the people who read it. The provider knows better, and it is asked
/// again before anything depends on it. So a failed write stops nothing.
fn noted<T>(written: Result<T>) {
    if let Err(error) = written {
        tracing::error!(%error, "the state of a card payment is not written down");
    }
}

/// What the agent reads when a provider did not hold a card. `what` says what could not be done.
fn refusal(what: &str, error: CardError) -> ApiError {
    match error {
        CardError::Declined(Decline {
            message,
            code,
            is_flagged,
        }) => ApiError::new(Code::RuleViolation, format!("the card was declined: {message}"))
            .with_detail("decline_reason", &message)
            .with_detail("decline_code", &code)
            .with_detail("risk_flagged", &is_flagged),
        CardError::Failed(error) => {
            tracing::error!(error, what, "a card provider did not do what it was asked");
            ApiError::new(Code::Internal, format!("{what}; nothing was charged"))
        }
    }
}

fn closed(message: &str) -> Error {
    refused(ApiError::conflict(message))
}
