//! Changing a booking: `/bookings/{itinerary_id}/changes` and `/change-requests`.
//!
//! There are two kinds of change:
//!
//! - A *change* moves the stay. It is a new booking followed by the cancellation of the old one, in
//!   that order, so the guest is never without a room. The old booking is cancelled only when the
//!   new one is confirmed.
//! - A *change request* is a wish for the same stay, such as another guest name. Nothing is priced
//!   or booked again, and the hotel or its supplier can refuse it.

use serde::{Deserialize, Serialize};

use super::booking::{Booking, BookingCancelled, BookingRoom};

/// What a change would cost. The preview reserves nothing and does not use up the token.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct ChangePreview {
    pub itinerary_id: String,
    pub test_mode: bool,
    /// `rebook`.
    pub kind: String,
    pub old_booking: ChangeOldBooking,
    pub new_stay: ChangeNewStay,
    pub cancellation_cost: ChangeCancellationCost,
    /// The old booking's currency, in which `new_total` and `difference` are given.
    pub currency: String,
    /// Left out, like `difference`, when no exchange rate leads to `currency`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new_total: Option<f64>,
    /// `new_total` less the refund of the old booking: what is paid on top of the amount already
    /// paid. Negative means that money comes back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub difference: Option<f64>,
    /// The difference compares two currencies at today's rate.
    pub fx_indicative: bool,
    /// Whether our change rule allows it. `refusal_reasons` says why not.
    pub eligible: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub refusal_reasons: Vec<ChangeRefusal>,
    /// Whether the rule is enforced. If not, a change that is not eligible is still accepted.
    pub guard_enforced: bool,
    pub execution_time_ms: i64,
    pub message: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct ChangeOldBooking {
    pub itinerary_id: String,
    pub status: String,
    pub property_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub property_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub room_name: String,
    pub checkin: String,
    pub checkout: String,
    pub nights: i64,
    pub occupancy: i64,
    pub room_count: i64,
    pub total_amount: f64,
    pub currency: String,
    pub refundable: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct ChangeNewStay {
    pub property_id: String,
    pub room_id: String,
    pub checkin: String,
    pub checkout: String,
    pub nights: i64,
    pub occupancy: i64,
    pub room_count: i64,
    /// What the supplier of the new stay charges, in its own currency.
    pub total_amount: f64,
    pub currency: String,
    pub refundable: bool,
    pub confirmation: String,
    /// When the held price of the new stay expires.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub expires_at: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rooms: Vec<BookingRoom>,
}

/// What cancelling the old booking costs at this moment, by the terms stored with it.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct ChangeCancellationCost {
    pub penalty_amount: f64,
    pub refund_amount: f64,
    pub currency: String,
    pub is_free_cancellation: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cancel_deadline: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct ChangeRefusal {
    /// `price_above_sold`, `price_not_comparable`, `cancellation_not_free` or
    /// `cancellation_unknown`.
    pub code: String,
    pub message: String,
}

/// The answer to a change that was made.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct BookingChanged {
    pub success: bool,
    pub test_mode: bool,
    pub change_id: String,
    pub kind: String,
    /// - `completed`: the new stay is booked and the old one cancelled.
    /// - `awaiting_new_confirmation`: the hotel has yet to confirm the new stay. The old booking
    ///   stays active until then.
    /// - `new_booked_old_cancel_unknown`: the new stay is booked, but whether the old one is
    ///   cancelled is not known. It is settled by hand and must not be booked again.
    pub status: String,
    pub itinerary_id: String,
    pub new_itinerary_id: String,
    pub new_booking: Option<Booking>,
    pub old_booking: Option<Booking>,
    /// `null` as long as the old booking is not known to be cancelled.
    pub cancellation: Option<BookingCancelled>,
    pub execution_time_ms: i64,
    pub message: String,
}

/// The changes that a booking was the old or the new side of.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct ChangeList {
    pub itinerary_id: String,
    pub total: i64,
    pub changes: Vec<Change>,
    pub execution_time_ms: i64,
}

/// One change a booking was part of.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Change {
    pub change_id: String,
    pub kind: String,
    /// As in [`BookingChanged`], or `in_progress` or `failed`.
    pub status: String,
    pub old_itinerary_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub new_itinerary_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_total: Option<f64>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub old_currency: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new_total: Option<f64>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub new_currency: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refund_amount: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub penalty_amount: Option<f64>,
    pub created_at: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub completed_at: String,
}

/// The answer to a change request, whatever its outcome.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct ChangeRequested {
    pub success: bool,
    pub test_mode: bool,
    pub change_request_id: String,
    pub itinerary_id: String,
    pub status: String,
    /// `supplier_api` when it was applied online, `email` when the supplier was written to.
    pub channel: String,
    pub change_request: ChangeRequest,
    pub execution_time_ms: i64,
    pub message: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct ChangeRequestList {
    pub itinerary_id: String,
    pub total: i64,
    pub change_requests: Vec<ChangeRequest>,
    pub execution_time_ms: i64,
}

/// A soft change that is sent to the hotel and has a status of its own.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct ChangeRequest {
    pub change_request_id: String,
    pub itinerary_id: String,
    /// `guest_name`, `special_request` or `other`.
    pub r#type: String,
    /// `in_progress`, `finalized` or `rejected`.
    pub status: String,
    pub channel: String,
    /// The room meant, counted from 0; left out for the booking as a whole.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room_index: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guest: Option<ChangeRequestGuest>,
    /// Replaces the booking's special request; it is not added to it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub special_request: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub message: String,
    /// Why the request was rejected, or how it was settled.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub resolution_note: String,
    pub created_at: String,
    pub updated_at: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub resolved_at: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct ChangeRequestGuest {
    pub first_name: String,
    pub last_name: String,
}
