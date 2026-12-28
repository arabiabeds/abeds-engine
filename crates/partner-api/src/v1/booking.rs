//! Quotes, bookings and cancellations: `/bookings`.
//!
//! ```text
//! rate_id of a search -> Quote            the price, confirmed with the supplier and held
//! prebook_token       -> BookingCreated   the token works once
//! itinerary_id        -> CancelQuote      what cancelling costs now
//!                     -> BookingCancelled
//! ```
//!
//! What a booking costs us is not part of these types: a partner sees only what it is charged.

pub use abeds_db::booking_room::{BookingRoom, RoomGuest};
use serde::{Deserialize, Serialize};

use super::is_default;
use super::rate::{CancelPenalty, TaxLine, TermsLink};

/// A price held for the partner. `hold_token` repeats `prebook_token` under its older name.
///
/// With several rooms the fields next to `rooms` describe the whole selection.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Quote {
    pub prebook_token: String,
    pub hold_token: String,
    pub expires_in_sec: i64,
    pub expires_at: String,
    pub property_id: String,
    pub room_id: String,
    /// Our handle, as it was sent; the supplier's rate code never leaves the server.
    pub rate_id: String,
    pub nightly_rate: f64,
    /// What the supplier charges, in its currency. The booking records this amount.
    pub total_rate: f64,
    pub currency: String,
    /// The same total in the currency the partner asked for, for display only.
    pub display_total_rate: f64,
    pub display_currency: String,
    pub refundable: bool,
    pub cancellation_policy: String,
    /// The first moment cancelling costs money; left out when the supplier states none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cancel_deadline: String,
    /// `instant` or `on_request`.
    pub confirmation: String,
    /// The taxes as the supplier's price check confirmed them. This and the fields up to `remarks`
    /// are left out when it states none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tax_lines: Vec<TaxLine>,
    #[serde(skip_serializing_if = "is_default")]
    pub taxes_and_fees: f64,
    #[serde(skip_serializing_if = "is_default")]
    pub due_at_property: f64,
    #[serde(skip_serializing_if = "is_default")]
    pub total_with_taxes: f64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub remarks: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub terms_links: Vec<TermsLink>,
    /// The bed the quote was priced for, in the supplier's wording.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub bed_type: String,
    pub test_mode: bool,
    pub execution_time_ms: i64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rooms: Vec<QuoteRoom>,
}

/// One requested room of a quote.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct QuoteRoom {
    /// Counted from 0.
    pub room_index: i64,
    pub room_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub room_name: String,
    pub rate_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub board_type: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub bed_type: String,
    pub nightly_rate: f64,
    pub total_rate: f64,
    pub refundable: bool,
    /// Finer than `refundable`. With `partially_refundable` some nights are never refunded, and
    /// `cancel_penalties` says what is.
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
    pub adults: i64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children_ages: Vec<i64>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct BookingCreated {
    pub success: bool,
    pub test_mode: bool,
    pub itinerary_id: String,
    pub booking_id: String,
    pub status: String,
    pub execution_time_ms: i64,
    pub booking: Option<Booking>,
    pub message: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct BookingList {
    pub total: i64,
    pub returned: i64,
    pub limit: i64,
    pub offset: i64,
    pub bookings: Vec<Booking>,
}

/// A booking as its owner reads it. The supplier fields are filled for portal sessions only.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Booking {
    pub booking_id: String,
    pub itinerary_id: String,
    pub property_id: String,
    pub property_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    /// This and the next two describe the first requested room. `rooms` has all of them.
    pub room_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub room_name: String,
    /// The supplier's own rate code, so it is empty in a partner's answer.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub rate_plan_id: String,
    pub checkin_date: String,
    pub checkout_date: String,
    pub nights: i64,
    /// With several rooms this depends on the supplier; `rooms` has the party of each.
    pub occupancy: i64,
    pub room_count: i64,
    /// `CONFIRMED`, `CANCELLED` or `PENDING`.
    pub status: String,
    /// What the guest is charged. It never changes, not even when rooms are cancelled.
    pub total_amount: f64,
    pub currency: String,
    /// The total in our three reporting currencies, with the rates used. They are frozen when the
    /// booking is made, so today's rates do not reproduce them. Always sent.
    pub sale_sar: f64,
    pub sale_to_sar_rate: f64,
    pub sale_usd: f64,
    pub sale_to_usd_rate: f64,
    pub sale_eur: f64,
    pub sale_to_eur_rate: f64,
    pub refundable: bool,
    pub guest: Guest,
    pub special_instructions: String,
    /// The hotel's own confirmation number; it can arrive long after the booking.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hcn: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supplier_id: Option<i64>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub supplier_code: String,
    pub created_at: String,
    pub updated_at: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub request_session_id: String,
    /// The booking this one was made to replace, after a change.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub replaces: String,
    /// The booking that a change made instead of this one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub replaced_by: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tax_lines: Vec<TaxLine>,
    #[serde(skip_serializing_if = "is_default")]
    pub due_at_property: f64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub remarks: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub terms_links: Vec<TermsLink>,
    /// In room order. Left out for a booking that stored no rooms.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rooms: Vec<BookingRoom>,
    /// The partner's own reference, as sent when it booked.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub client_reference: String,
    /// The total without the cancelled rooms. Sent once a room of several is cancelled.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_total_amount: Option<f64>,
}

/// The lead guest.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Guest {
    pub first_name: String,
    pub last_name: String,
    pub email: String,
    pub phone: String,
    pub address: BillingAddress,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub birth_date: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct BillingAddress {
    pub line1: String,
    pub city: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub state_province: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub postal_code: String,
    pub country_code: String,
}

/// The answer to a changed guest or note; the stay itself does not change here.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct BookingUpdated {
    pub success: bool,
    pub test_mode: bool,
    pub itinerary_id: String,
    pub execution_time_ms: i64,
    pub booking: Option<Booking>,
    pub message: String,
}

/// The answer of a cancellation. The room fields are sent only when rooms were cancelled one by
/// one.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct BookingCancelled {
    pub success: bool,
    pub test_mode: bool,
    pub itinerary_id: String,
    /// The booking's status afterwards: `CONFIRMED` while a room is still booked.
    pub status: String,
    /// For the rooms the request covers. A request that names no rooms covers all of them, also
    /// those cancelled before.
    pub refund_amount: f64,
    pub currency: String,
    pub execution_time_ms: i64,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub penalty_amount: Option<f64>,
    /// The rooms that this request cancelled. `rooms` can hold more: every room it covers.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cancelled_room_indexes: Vec<i64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rooms: Vec<RoomCancellation>,
    /// Left out once no active room remains.
    #[serde(skip_serializing_if = "is_default")]
    pub partially_cancelled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_room_count: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_total_amount: Option<f64>,
    /// Only for an operator who cancelled what an agency had booked: whether the agency is refunded, `settled`,
    /// `pending` or `review`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub retail_settlement: String,
}

/// What the cancellation of one room gave back.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct RoomCancellation {
    pub room_index: i64,
    pub status: String,
    pub refund_amount: f64,
    pub penalty_amount: f64,
    /// The room was cancelled before this request; its figures are the stored ones.
    #[serde(skip_serializing_if = "is_default")]
    pub already_cancelled: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cancelled_at: String,
}

/// What a cancellation would cost now, by the terms stored with the booking. A request may name
/// some rooms; the sums then cover only those.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct CancelQuote {
    pub itinerary_id: String,
    pub currency: String,
    pub penalty_amount: f64,
    pub refund_amount: f64,
    pub is_free_cancellation: bool,
    /// With several rooms, the earliest deadline among those still active.
    pub cancel_deadline: String,
    pub execution_time_ms: i64,
    pub message: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub room_indexes: Vec<i64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rooms: Vec<RoomPenalty>,
}

/// What cancelling one room would cost now.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct RoomPenalty {
    pub room_index: i64,
    pub penalty_amount: f64,
    pub refund_amount: f64,
    pub is_free_cancellation: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cancel_deadline: String,
    #[serde(skip_serializing_if = "is_default")]
    pub already_cancelled: bool,
}
