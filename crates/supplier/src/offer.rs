//! A search and its answer, and the quote made from one offer.

use std::time::Duration;

use jiff::Timestamp;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};

/// One requested room.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoomOccupancy {
    pub adults: u32,
    pub children_ages: Vec<u32>,
}

/// Prices for some of the supplier's own properties. A supplier never learns the destination.
#[derive(Clone, Copy, Debug)]
pub struct SearchRequest<'a> {
    pub property_codes: &'a [String],
    pub checkin: Date,
    pub checkout: Date,
    pub occupancy: &'a [RoomOccupancy],
    pub currency: &'a str,
    /// The lead guest's country, ISO 3166-1 alpha-2. Empty: the supplier account's default.
    pub nationality: &'a str,
    /// The country the sale is made in, which is not the guest's nationality. Expedia requires it
    /// to match the point of sale; the other suppliers do not read it. Empty: the account's default.
    pub point_of_sale_country: &'a str,
    /// The whole time this supplier gets for the search. A supplier with a time limit of its own
    /// (Juniper) derives it from this and keeps a margin for the way back, so the caller passes the
    /// full value.
    pub engine_timeout: Option<Duration>,
    /// The traveller asked for one hotel and not for a destination. This is the intent and not the
    /// size of the batch: a destination may hold one hotel. Juniper tunes its engine by it.
    pub single_hotel: bool,
}

/// The normalised meal plan. A wording that fits none stays unclassified, and the supplier's own
/// text is always kept beside it. Every plan except room only includes breakfast.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub enum Board {
    #[serde(rename = "RO")]
    RoomOnly,
    #[serde(rename = "BB")]
    Breakfast,
    #[serde(rename = "HB")]
    HalfBoard,
    #[serde(rename = "FB")]
    FullBoard,
    #[serde(rename = "AI")]
    AllInclusive,
}

impl Board {
    pub const ALL: [Self; 5] = [
        Self::RoomOnly,
        Self::Breakfast,
        Self::HalfBoard,
        Self::FullBoard,
        Self::AllInclusive,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::RoomOnly => "RO",
            Self::Breakfast => "BB",
            Self::HalfBoard => "HB",
            Self::FullBoard => "FB",
            Self::AllInclusive => "AI",
        }
    }

    /// The board of one of the five codes, written exactly like that.
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|board| board.as_str() == code)
    }
}

/// What the supplier's terms give back, finer than its boolean.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Refundability {
    Refundable,
    NonRefundable,
    /// Some nights are never refunded; the penalties say what is.
    PartiallyRefundable,
}

impl Refundability {
    /// What a supplier's plain yes or no says.
    pub fn of(is_refundable: bool) -> Self {
        if is_refundable {
            Self::Refundable
        } else {
            Self::NonRefundable
        }
    }

    /// The serialised spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Refundable => "refundable",
            Self::NonRefundable => "non_refundable",
            Self::PartiallyRefundable => "partially_refundable",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Confirmation {
    Instant,
    /// The hotel confirms later; the booking is pending until it does.
    OnRequest,
}

impl Confirmation {
    /// The serialised spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Instant => "instant",
            Self::OnRequest => "on_request",
        }
    }
}

/// Cancelling between `start` and `end` costs an amount, a percentage of the total or a number of
/// nights, whichever the supplier stated. The field names are part of stored States.
///
/// The times are RFC 3339 texts because a supplier's own offset is kept as it came. An empty `end`
/// means until check-in.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CancelPenalty {
    pub start: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub end: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub amount: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub percent: f64,
    #[serde(skip_serializing_if = "is_none")]
    pub nights: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub currency: String,
}

impl CancelPenalty {
    pub fn charges(&self) -> bool {
        self.amount > 0.0 || self.percent > 0.0 || self.nights > 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaxKind {
    Tax,
    Fee,
}

impl TaxKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tax => "tax",
            Self::Fee => "fee",
        }
    }
}

/// One tax or fee of a rate. An included line is part of the total; any other is paid at the hotel
/// on top of it. The field names are part of stored States, and so is `kind` as a text: a State
/// must open whatever word an older release wrote.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TaxLine {
    /// A [`TaxKind`].
    pub kind: String,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub amount: f64,
    pub currency: String,
    pub included: bool,
    /// What the hotel collects in its own currency, when that differs (Rapid states both).
    #[serde(skip_serializing_if = "is_zero")]
    pub local_amount: f64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub local_currency: String,
}

/// A bed configuration of a rate, at the same price and terms. Choosing one is a wish: the hotel
/// honours it when it has that room free, and the traveller must be told so.
#[derive(Clone, Debug, PartialEq)]
pub struct BedOption {
    pub id: String,
    /// The supplier's wording ("1 King Bed and 1 Twin Sofa Bed").
    pub description: String,
    pub beds: Vec<BedConfiguration>,
    /// Quotes the same rate with this bed.
    pub state: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BedConfiguration {
    pub kind: String,
    pub size: String,
    pub quantity: i64,
}

/// The bed a quote or a booking was made with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BedChoice {
    pub id: String,
    /// Empty when only the id is known.
    pub description: String,
}

/// A document of the supplier's that must be shown with its rates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TermsLink {
    /// Whose terms they are: `supplier_terms` or `agent_terms`.
    pub kind: String,
    /// The supplier's own wording, to be shown as it is.
    pub label: String,
    pub url: String,
}

/// Nights that are charged in full from the moment of booking, whatever the cancellation windows
/// say (Rapid).
///
/// The windows of the offer already include them, so a reader of only the windows is right; this is
/// the detail behind those windows.
#[derive(Clone, Debug, PartialEq)]
pub struct NonrefundableRange {
    /// Dates of the hotel's calendar, the last one included.
    pub start: String,
    pub end: String,
    /// How many nights of this stay the range covers. A night two ranges name counts in the first.
    pub nights: i64,
    /// Their price over every room, with nightly taxes and fees. `None` when the nights could not be
    /// priced: the windows then charge the whole total, never nothing.
    pub amount: Option<f64>,
    pub currency: String,
}

/// One room at one rate in one property.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub supplier_code: String,
    /// The property code as the caller wrote it.
    pub property_id: String,
    pub room_id: String,
    /// The supplier's own name, or the room's id when it states none. The engine shows its own name of
    /// a room it knows.
    pub room_name: String,
    pub rate_id: String,
    pub board: Option<Board>,
    pub board_name: String,
    pub refundable: bool,
    /// `None`: not classified, `refundable` is all there is.
    pub refundability: Option<Refundability>,
    pub cancel_penalties: Vec<CancelPenalty>,
    /// The price of the rooms this offer covers, together.
    pub total_amount: f64,
    pub currency: String,
    pub confirmation: Option<Confirmation>,
    pub expires_at: Option<Timestamp>,
    pub tax_lines: Vec<TaxLine>,
    /// Remarks of the hotel and the rate, in the supplier's order. The supplier requires them to be
    /// shown before and after booking.
    pub remarks: Vec<String>,
    /// The requested rooms this offer prices, counted from 0. Empty means all of them.
    pub room_indexes: Vec<usize>,
    /// The first option is the offer itself, with the same State, so a caller that ignores the list
    /// quotes the default bed.
    pub bed_options: Vec<BedOption>,
    pub nonrefundable_ranges: Vec<NonrefundableRange>,
    pub state: Vec<u8>,
}

/// The offer the caller expects behind a State, so that a State of something else is refused.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RevalidationRequest {
    pub property_id: String,
    pub room_id: String,
    pub rate_id: String,
    pub checkin: String,
    pub checkout: String,
    pub occupancy: u32,
    pub currency: String,
}

/// An offer the supplier has confirmed again, ready to book.
///
/// With several rooms the cancellation windows are in [`Quote::rooms`], each against its own room's
/// price, and `cancel_penalties` may be empty. That does **not** mean free cancellation.
#[derive(Clone, Debug, PartialEq)]
pub struct Quote {
    pub nightly_amount: f64,
    pub total_amount: f64,
    pub currency: String,
    /// Every room is refundable.
    pub refundable: bool,
    /// Never derived from `refundable`: Rapid states a partially refundable rate as not refundable,
    /// HyperGuest and iOL as refundable.
    pub refundability: Option<Refundability>,
    pub cancellation_policy: String,
    pub cancel_penalties: Vec<CancelPenalty>,
    /// The first moment a cancellation costs something, over every room. RFC 3339 without a fraction,
    /// in the supplier's own offset like the times of a window; empty when there is none.
    pub cancel_deadline: String,
    pub confirmation: Option<Confirmation>,
    pub expires_at: Option<Timestamp>,
    pub remarks: Vec<String>,
    pub bed: Option<BedChoice>,
    pub nonrefundable_ranges: Vec<NonrefundableRange>,
    pub tax_lines: Vec<TaxLine>,
    /// One entry per requested room, for a supplier that prices rooms one by one.
    pub rooms: Vec<QuoteRoom>,
    pub state: Vec<u8>,
}

/// One requested room of a [`Quote`].
#[derive(Clone, Debug, PartialEq)]
pub struct QuoteRoom {
    pub room_index: usize,
    pub room_id: String,
    pub room_name: String,
    pub rate_id: String,
    pub board: Option<Board>,
    pub adults: u32,
    pub children_ages: Vec<u32>,
    pub nightly_amount: f64,
    /// 0 when the supplier prices the rooms only together.
    pub total_amount: f64,
    pub refundable: bool,
    pub refundability: Option<Refundability>,
    pub cancellation_policy: String,
    /// Like [`Quote::cancel_deadline`], for this room.
    pub cancel_deadline: String,
    pub cancel_penalties: Vec<CancelPenalty>,
    pub tax_lines: Vec<TaxLine>,
    pub remarks: Vec<String>,
}

fn is_zero(value: &f64) -> bool {
    *value == 0.0
}

fn is_none(value: &i64) -> bool {
    *value == 0
}
