//! A supplier's offer, and the terms it shares with the rate plan of an answer.
//!
//! Every supplier's answer is reduced to [`Offer`] before anything is compared, so the rest of the
//! search has no supplier of its own to know about.

use abeds_db::booking_room;
pub use abeds_supplier::{Board, Confirmation, Refundability};
use jiff::Timestamp;
use serde::{Serialize, Serializer};

/// One rate a supplier offered. Its texts are borrowed: from the supplier's answer on the way into
/// a [`Pool`](crate::Pool), from the pool on the way out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Offer<'a> {
    pub supplier_code: &'a str,
    pub property_id: &'a str,
    /// The supplier's own room id: the key of our content for the room, and what a client books.
    pub source_room_id: &'a str,
    pub room_name: &'a str,
    pub rate_id: &'a str,
    /// Our own handle of this offer; [`Pool::find`](crate::Pool::find) looks it up.
    pub offer_id: &'a str,
    /// The supplier's own boolean. It decides alone when `refundability` is `None`.
    pub refundable: bool,
    pub refundability: Option<Refundability>,
    /// For the whole stay and for all the rooms of `room_indexes` together.
    pub total_amount: f64,
    pub currency: &'a str,
    /// `None` when the supplier does not say, which the contract reads as instant.
    pub confirmation: Option<Confirmation>,
    /// `None` when the supplier's meal plan could not be classified; `board_name` is its own
    /// wording.
    pub board: Option<Board>,
    pub board_name: &'a str,
    /// When the supplier stops honouring it, to the second. `None` when it does not say.
    pub expires_at: Option<Timestamp>,
    /// In the offer's currency unless a window names another. The same holds for `tax_lines`.
    pub cancel_penalties: Vec<CancelPenalty<'a>>,
    pub tax_lines: Vec<TaxLine<'a>>,
    pub remarks: Vec<&'a str>,
    /// The requested rooms this offer prices, counted from 0; empty means the whole party.
    pub room_indexes: Vec<u8>,
    /// Choices on this same offer, not offers of their own: nothing that counts or compares offers
    /// reads them. The first is the default and its id is the offer's own.
    pub bed_options: Vec<BedOption<'a>>,
}

/// Writes an unclassified board as `""`, which is what the contract carries.
pub(crate) fn board_or_empty<S: Serializer>(board: &Option<Board>, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(board.map_or("", Board::as_str))
}

/// A cancellation window and what cancelling inside it costs: an amount, a percentage of the total
/// or a number of nights, whichever the supplier stated. A window with none of them is free.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct CancelPenalty<'a> {
    pub start: &'a str,
    /// Empty means until check-in.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub end: &'a str,
    #[serde(skip_serializing_if = "is_zero")]
    pub amount: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub percent: f64,
    #[serde(skip_serializing_if = "is_none")]
    pub nights: u32,
    #[serde(skip_serializing_if = "str::is_empty")]
    pub currency: &'a str,
}

impl CancelPenalty<'_> {
    /// A supplier also states free windows, so having a window does not mean that cancelling costs.
    pub(crate) fn charges(&self) -> bool {
        self.amount > 0.0 || self.percent > 0.0 || self.nights > 0
    }
}

// The texts of an offer are borrowed; what is stored or sent to a partner owns them.
impl From<&CancelPenalty<'_>> for booking_room::CancelPenalty {
    fn from(penalty: &CancelPenalty) -> Self {
        Self {
            start: penalty.start.to_owned(),
            end: penalty.end.to_owned(),
            amount: penalty.amount,
            percent: penalty.percent,
            nights: penalty.nights.into(),
            currency: penalty.currency.to_owned(),
        }
    }
}

/// One tax or fee a supplier states on a rate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct TaxLine<'a> {
    /// `tax` or `fee`.
    pub kind: &'a str,
    pub name: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    pub description: &'a str,
    pub amount: f64,
    pub currency: &'a str,
    /// Part of the total. Otherwise it is paid at the property, on top of the total.
    pub included: bool,
    /// The amount in the property's own currency, when that differs. Never converted.
    #[serde(skip_serializing_if = "is_zero")]
    pub local_amount: f64,
    #[serde(skip_serializing_if = "str::is_empty")]
    pub local_currency: &'a str,
    /// Our own type for the supplier's `name`; empty while the name is not mapped.
    #[serde(rename = "type", skip_serializing_if = "str::is_empty")]
    pub tax_type: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    pub category: &'a str,
}

impl<'a> From<&'a booking_room::TaxLine> for TaxLine<'a> {
    fn from(line: &'a booking_room::TaxLine) -> Self {
        Self {
            kind: &line.kind,
            name: &line.name,
            description: &line.description,
            amount: line.amount,
            currency: &line.currency,
            included: line.included,
            local_amount: line.local_amount,
            local_currency: &line.local_currency,
            tax_type: &line.r#type,
            category: &line.category,
        }
    }
}

impl From<&TaxLine<'_>> for booking_room::TaxLine {
    fn from(line: &TaxLine) -> Self {
        Self {
            kind: line.kind.to_owned(),
            name: line.name.to_owned(),
            description: line.description.to_owned(),
            amount: line.amount,
            currency: line.currency.to_owned(),
            included: line.included,
            local_amount: line.local_amount,
            local_currency: line.local_currency.to_owned(),
            r#type: line.tax_type.to_owned(),
            category: line.category.to_owned(),
        }
    }
}

/// A bed choice of a rate; its id quotes the same rate with that bed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct BedOption<'a> {
    pub rate_id: &'a str,
    pub description: &'a str,
}

// These three keep an empty optional field out of an answer, as `omitempty` does in Go.
pub(crate) fn is_empty(text: &crate::Text) -> bool {
    text.is_empty()
}

pub(crate) fn is_zero(value: &f64) -> bool {
    *value == 0.0
}

pub(crate) fn is_none(value: &u32) -> bool {
    *value == 0
}
