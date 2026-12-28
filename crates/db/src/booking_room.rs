//! The rooms of a quote and of a booking, as they are stored and as a partner reads them.
//!
//! A hold and a booking keep their rooms as one JSON document. The partner API sends the same
//! document, so its fields are described once, here, and v1 takes them over.
//!
//! The Go service reads and writes these documents too. The names, the order and the fields that are
//! left out when they are empty are therefore fixed. A field may only be added.

use serde::{Deserialize, Serialize};

/// One requested room of a quote or of a booking.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct BookingRoom {
    /// Counted from 0.
    pub room_index: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub room_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub room_name: String,
    /// Our handle of the quoted offer.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub rate_id: String,
    /// The supplier's own rate code. A partner's answer never carries it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub rate_plan_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub board_type: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub bed_type: String,
    pub adults: i64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children_ages: Vec<i64>,
    #[serde(skip_serializing_if = "is_default")]
    pub nightly_amount: f64,
    /// 0 when the supplier prices the rooms only together.
    pub total_amount: f64,
    pub refundable: bool,
    /// The state a refund follows; `refundable` is only the supplier's boolean.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub refundability: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cancellation_policy: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cancel_deadline: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cancel_penalties: Vec<CancelPenalty>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tax_lines: Vec<TaxLine>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub remarks: Vec<String>,
    /// The guests named for the room, adults before children. A quote has none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub guests: Vec<RoomGuest>,
    /// `CANCELLED`, or left out while the room is active.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub status: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cancelled_at: String,
    /// What the partner gets back for the cancelled room and what it is charged, by our policy.
    /// The supplier's own figures are never stored here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refund_amount: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub penalty_amount: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct RoomGuest {
    pub first_name: String,
    pub last_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub birth_date: String,
}

/// One cancellation window. It costs an amount, a percentage or a number of nights, whichever the
/// supplier stated.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct CancelPenalty {
    pub start: String,
    /// Empty means until check-in.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub end: String,
    #[serde(skip_serializing_if = "is_default")]
    pub amount: f64,
    #[serde(skip_serializing_if = "is_default")]
    pub percent: f64,
    #[serde(skip_serializing_if = "is_default")]
    pub nights: i64,
    /// The currency of `amount`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub currency: String,
}

/// One tax or fee a supplier states on a rate.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct TaxLine {
    /// `tax` or `fee`.
    pub kind: String,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub amount: f64,
    pub currency: String,
    /// Part of the total. Otherwise it is paid at the property.
    pub included: bool,
    /// The amount in the property's own currency, when it differs. Never converted.
    #[serde(skip_serializing_if = "is_default")]
    pub local_amount: f64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub local_currency: String,
    /// Our own type for the supplier's `name`; left out while the name is not mapped. A stored line
    /// keeps the type it had when it was booked.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub r#type: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub category: String,
}

/// A supplier document that must be shown with its rate.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct TermsLink {
    /// `supplier_terms` or `agent_terms` today; a partner ignores a type it does not know.
    pub r#type: String,
    /// The supplier's own wording, to be shown as it is.
    pub label: String,
    pub url: String,
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}
