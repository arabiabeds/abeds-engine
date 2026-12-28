//! Taking money from cards.
//!
//! The retail site talks to a [`Gateway`] and never to a provider. [`Stripe`] and [`Checkout`] are two of them, and
//! another provider is another file here.
//!
//! All of them work in the same order, and that order is why nobody pays for a booking they do not get:
//!
//! ```text
//! open ──> the browser gives the card to the provider ──> held ──> capture     it is booked, the money is taken
//!                                                           └────> release     it is not, nothing was ever charged
//! ```
//!
//! The number of a card never comes here. The browser sends it to the provider with the provider's own form.
//!
//! Every request that changes something has a key. A provider answers a key it knows with what it did the first time,
//! so a request can be repeated when its answer was lost.

mod checkout;
mod stripe;

use async_trait::async_trait;
use hmac::{Hmac, KeyInit as _, Mac as _};
use jiff::{SignedDuration, Timestamp};
use laravel::http::HeaderMap;
use serde::Deserialize;
use sha2::Sha256;

pub use checkout::{Checkout, Environment};
pub use stripe::Stripe;

/// How old a provider's notice may be, or how far ahead its clock. Somebody who recorded one cannot send it again later.
const MAX_NOTICE_AGE: SignedDuration = SignedDuration::from_mins(5);

/// Where a card stands. The words are Stripe's; they are stored, and the pages of the site read them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Nothing is held: no card was given yet, or it was refused.
    RequiresPaymentMethod,
    RequiresConfirmation,
    /// The bank asks the holder something (3-D Secure).
    RequiresAction,
    /// It was asked for, and the provider has not said yet.
    Processing,
    #[serde(rename = "requires_capture")]
    Held,
    #[serde(rename = "succeeded")]
    Captured,
    Canceled,
    #[default]
    #[serde(other)]
    Unknown,
}

impl Status {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RequiresPaymentMethod => "requires_payment_method",
            Self::RequiresConfirmation => "requires_confirmation",
            Self::RequiresAction => "requires_action",
            Self::Processing => "processing",
            Self::Held => "requires_capture",
            Self::Captured => "succeeded",
            Self::Canceled => "canceled",
            Self::Unknown => "unknown",
        }
    }
}

/// One card as its provider knows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Card {
    /// The provider's id of the payment, or our own while it has none.
    pub id: String,
    /// With this the browser confirms the card at the provider. Only in the answer to [`Gateway::open`], and empty when
    /// the provider hands out tokens instead.
    pub client_secret: String,
    pub status: Status,
    /// In the smallest unit of its currency, like every amount here.
    pub amount: i64,
    pub brand: String,
    pub last4: String,
    /// Where the browser has to go before the money is held. Empty when it need not go anywhere.
    pub redirect_url: String,
    /// Why it cannot be used. A held card has one too when the provider's risk checks warn of it.
    pub refusal: Option<Decline>,
}

impl Card {
    /// The money is held, and nobody warns of the card.
    #[must_use]
    pub fn is_good(&self) -> bool {
        self.status == Status::Held && self.refusal.is_none()
    }
}

/// What the holder of a card may read about a refusal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Decline {
    pub message: String,
    /// The provider's own code.
    pub code: String,
    /// The provider's risk checks refused it, and not the bank.
    pub is_flagged: bool,
}

/// What became of a capture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Capture {
    /// The amount of the card is what was taken, 0 when the provider does not say.
    Taken(Card),
    /// The provider has accepted it and tells later.
    Pending,
    /// No money was taken. Unless `is_held`, none can be taken any more.
    Refused { decline: Decline, is_held: bool },
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("payment declined: {}", .0.message)]
    Declined(Decline),
    /// No answer, or one that is not about the card. The provider may have done what it was asked.
    #[error("{0}")]
    Failed(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Money to hold on one card.
#[derive(Clone, Debug)]
pub struct NewHold<'a> {
    pub amount: i64,
    /// In capitals.
    pub currency: &'a str,
    pub description: String,
    /// Shown next to the payment in the provider's own pages.
    pub metadata: Vec<(&'static str, String)>,
    /// At most 64 characters, as everywhere here: no provider takes less.
    pub key: String,
}

/// A card that the provider keeps for us under a token.
#[derive(Clone, Debug)]
pub struct Token<'a> {
    pub token: &'a str,
    /// Our own id of the payment, from [`Gateway::open`].
    pub reference: &'a str,
    /// Who pays. Can be empty.
    pub payer: &'a str,
    /// Where the browser comes back to when the bank has asked its question.
    pub success_url: String,
    pub failure_url: String,
}

/// Something the provider tells without being asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub id: String,
    /// The provider's name for what happened.
    pub kind: String,
    /// The provider's id of the payment. Empty when it is about something else.
    pub card: String,
    pub change: Option<Change>,
    /// Why the card was refused, or that somebody warns of it.
    pub refusal: Option<Decline>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// So much was taken, 0 when the provider does not say.
    Captured(i64),
    /// A capture that was accepted came to nothing. The money is still held.
    CaptureRefused(Decline),
    Became(Status),
}

/// The signature of a notice is wrong or too old, or it cannot be read. It is not from the provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotSigned;

#[async_trait]
pub trait Gateway: Send + Sync {
    /// As it is stored and as the pages of the site name it.
    fn name(&self) -> &'static str;

    /// With this the browser loads the provider's form.
    fn publishable_key(&self) -> &str;

    /// `None` when the browser confirms a card with the provider itself.
    fn by_token(&self) -> Option<&dyn ByToken> {
        None
    }

    /// Prepares a payment. Nothing is held yet.
    async fn open(&self, hold: &NewHold<'_>) -> Result<Card>;

    async fn find(&self, id: &str) -> Result<Card>;

    /// Takes held money. An [`Error::Failed`] says that nobody knows whether it was taken.
    async fn capture(&self, id: &str, amount: i64, key: &str) -> Result<Capture>;

    /// What became of a capture that was pending. An error only says that it could not be read.
    async fn captured(&self, id: &str) -> Result<Capture>;

    /// Gives held money free. There may be nothing to free, and that is no error.
    async fn release(&self, id: &str, key: &str) -> Result<()>;

    /// Gives taken money back.
    async fn refund(&self, id: &str, amount: i64, key: &str) -> Result<()>;

    /// Reads a notice of the provider, once its signature is checked. The same one can come twice.
    fn notice(&self, headers: &HeaderMap, body: &[u8], now: Timestamp) -> Result<Notice, NotSigned>;
}

/// A provider that gives the browser a token for the card, with which we hold the money.
#[async_trait]
pub trait ByToken: Send + Sync {
    /// The card has a new id, the provider's.
    async fn hold(&self, hold: &NewHold<'_>, token: &Token<'_>) -> Result<Card>;
}

// The currencies without a smaller unit, and those with a thousand of them.
const WHOLE: [&str; 16] = [
    "BIF", "CLP", "DJF", "GNF", "JPY", "KMF", "KRW", "MGA", "PYG", "RWF", "UGX", "VND", "VUV", "XAF", "XOF", "XPF",
];
const THOUSANDTHS: [&str; 5] = ["BHD", "JOD", "KWD", "OMR", "TND"];

fn units(currency: &str) -> f64 {
    let is_in = |currencies: &[&str]| currencies.iter().any(|one| one.eq_ignore_ascii_case(currency));
    if is_in(&WHOLE) {
        1.0
    } else if is_in(&THOUSANDTHS) {
        1000.0
    } else {
        100.0
    }
}

/// An amount in the smallest unit of its currency.
#[must_use]
pub fn to_minor(amount: f64, currency: &str) -> i64 {
    (amount * units(currency)).round() as i64
}

#[must_use]
pub fn from_minor(amount: i64, currency: &str) -> f64 {
    amount as f64 / units(currency)
}

/// Whether `signature`, in hex, is the one of `parts` in a row. A secret that was not set signs nothing.
fn is_signed(secret: &str, parts: &[&[u8]], signature: &str) -> bool {
    let Ok(signature) = hex::decode(signature) else {
        return false;
    };
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("a key of any length will do");
    for part in parts {
        mac.update(part);
    }
    !secret.is_empty() && mac.verify_slice(&signature).is_ok()
}

fn is_recent(at: Timestamp, now: Timestamp) -> bool {
    now.duration_since(at).abs() <= MAX_NOTICE_AGE
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> &'a str {
    let value = headers.get(name).and_then(|value| value.to_str().ok());
    value.unwrap_or_default().trim()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_currency_can_have_no_smaller_unit_or_a_thousand() {
        for (amount, currency, minor) in [
            (12.34, "USD", 1234),
            (0.29, "EUR", 29),
            (1200.0, "jpy", 1200),
            (12.345, "KWD", 12_345),
            (12.34, "bhd", 12_340),
        ] {
            assert_eq!(to_minor(amount, currency), minor, "{currency}");
            assert_eq!(from_minor(minor, currency), amount, "{currency}");
        }
    }
}
