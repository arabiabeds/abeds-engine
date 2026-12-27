//! What the assistant can look up, and what it can propose.
//!
//! The tools go through the functions the pages use, so the permissions and the reach of the user hold for the model
//! too. They leave out what the pages show and a chat has no use for: the price of the customer, the margins, and what
//! other agencies pay.

use abeds_auth::retail::{Permission, RetailPrincipal};
use abeds_db::Result;
use abeds_foundation::error::ApiError;
use abeds_foundation::json::to_raw;
use jiff::Timestamp;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::json;
use serde_json::value::RawValue;

use super::assistant::{ToolCall, clipped};
use crate::bookings::{has_documents, reach_booking};
use crate::{BookingList, BookingPage, RetailService};

const MAX_FOUND: i64 = 8;
/// In bytes. The gateway has no limit of its own for what a question may cost.
const MAX_RESULT: usize = 6000;
const MAX_ACTIONS: usize = 3;

/// Something the assistant proposes to do.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct Action {
    /// `share_voucher`, `cancel_booking` or `open_ticket`. Only the last one is about no booking.
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub booking_id: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub itinerary_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hotel_name: String,
    /// The guest's, for the voucher.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub email: String,
}

/// A booking as the model reads it.
#[derive(Serialize)]
struct KnownBooking<'a> {
    booking_id: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    booking_reference: Option<&'a str>,
    status: &'a str,
    hotel: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    room: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    board: &'a str,
    checkin: Date,
    checkout: Date,
    #[serde(skip_serializing_if = "String::is_empty")]
    guest: String,
    price_my_agency_pays: f64,
    currency: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    refundability: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    free_cancellation_until: Option<Timestamp>,
    #[serde(skip_serializing_if = "str::is_empty")]
    hotel_confirmation_number: &'a str,
    can_cancel: bool,
    booked_by_my_agency: bool,
}

impl Action {
    pub(super) fn open_ticket() -> Self {
        Self {
            kind: "open_ticket".to_owned(),
            ..Self::default()
        }
    }
}

impl RetailService {
    /// Uses a tool. The model reads a refusal as `{"error": ...}` and can ask better.
    pub(super) async fn look_up(&self, who: &RetailPrincipal, call: &ToolCall) -> Result<Box<RawValue>> {
        let found = match self.find(who, call).await {
            Ok(found) if found.get().len() <= MAX_RESULT => return Ok(found),
            Ok(_) => "the result was too large; ask for something narrower".to_owned(),
            Err(error) => match error.downcast_ref::<ApiError>() {
                Some(refusal) => refusal.message.clone(),
                None => {
                    tracing::error!(%error, tool = call.name, "a tool of the assistant failed");
                    "this is not available right now".to_owned()
                }
            },
        };
        Ok(to_raw(&json!({"error": found}))?)
    }

    async fn find(&self, who: &RetailPrincipal, call: &ToolCall) -> Result<Box<RawValue>> {
        let text = |name: &str, most| clipped(call.args[name].as_str().unwrap_or_default().trim(), most);
        let day = |name: &str| Some(text(name, 10)).filter(|day| is_day(day)).unwrap_or_default();
        let booking_id = call.args["booking_id"].as_f64().unwrap_or_default() as i64;
        let found = match &*call.name {
            "find_bookings" => {
                let list = BookingList {
                    text: text("query", 100),
                    status: text("status", 20),
                    from: day("from"),
                    to: day("to"),
                    limit: MAX_FOUND,
                    ..BookingList::default()
                };
                let (total, bookings) = self.bookings(who, &list).await?;
                let bookings: Vec<_> = bookings.iter().map(KnownBooking::from).collect();
                to_raw(&json!({"total": total, "bookings": bookings}))
            }
            "get_booking" => to_raw(&KnownBooking::from(&self.booking(who, booking_id).await?)),
            "cancellation_preview" => {
                let terms = self.cancel_terms(who, None, booking_id, &[]).await?;
                to_raw(&json!({
                    "booking_id": terms.booking_id,
                    "refund": terms.refund,
                    "penalty": terms.penalty,
                    "currency": terms.currency,
                    "free_cancellation": terms.is_free,
                    "inside_agency_buffer": terms.is_in_buffer,
                    "free_cancellation_until": terms.cancel_deadline,
                    "note": "nothing was cancelled; the agent must press the confirm button",
                }))
            }
            "credit" => {
                let credit = self.credit(who, who.user.agency_id).await?;
                to_raw(&json!({
                    "credit_limit": credit.credit_limit,
                    "outstanding": credit.outstanding,
                    "available": credit.available,
                    "currency": credit.credit_currency,
                    "unlimited": credit.unlimited,
                }))
            }
            _ => to_raw(&json!({"error": "unknown tool"})),
        };
        Ok(found?)
    }

    /// The actions that the user could really take, each once. What the model says about a booking is not believed: only
    /// its id counts.
    pub(super) async fn possible(&self, who: &RetailPrincipal, proposed: Vec<Action>) -> Result<Vec<Action>> {
        let mut possible = Vec::new();
        for action in proposed {
            let action = match &*action.kind {
                "open_ticket" => Some(Action::open_ticket()),
                "share_voucher" | "cancel_booking" => about_a_booking(who, action).await?,
                _ => None,
            };
            possible.extend(action.filter(|action| !possible.contains(action)));
            if possible.len() == MAX_ACTIONS {
                break;
            }
        }
        Ok(possible)
    }
}

async fn about_a_booking(who: &RetailPrincipal, action: Action) -> Result<Option<Action>> {
    let booking = match reach_booking(who, action.booking_id).await {
        Ok(booking) => booking,
        Err(error) if error.downcast_ref::<ApiError>().is_some() => return Ok(None),
        Err(error) => return Err(error),
    };
    let is_possible = if action.kind == "share_voucher" {
        has_documents(&booking)
    } else {
        booking.is_live() && who.can(Permission::Cancel)
    };
    Ok(is_possible.then(|| Action {
        kind: action.kind,
        booking_id: booking.id,
        itinerary_id: booking.itinerary_id.unwrap_or_default(),
        hotel_name: booking.hotel_name,
        email: booking.guest_email,
    }))
}

impl<'a> From<&'a BookingPage> for KnownBooking<'a> {
    fn from(page: &'a BookingPage) -> Self {
        let booking = &page.booking;
        let guest = format!("{} {}", booking.guest_first_name, booking.guest_last_name);
        Self {
            booking_id: booking.id,
            booking_reference: booking.itinerary_id.as_deref().filter(|id| !id.is_empty()),
            status: &booking.status,
            hotel: &booking.hotel_name,
            room: &booking.room_name,
            board: &booking.board_name,
            checkin: booking.checkin,
            checkout: booking.checkout,
            guest: guest.trim().to_owned(),
            price_my_agency_pays: page.my_cost,
            currency: &booking.currency,
            refundability: &booking.refundability,
            free_cancellation_until: booking.agency_deadline,
            hotel_confirmation_number: &page.hotel_confirmation_number,
            can_cancel: page.can_cancel,
            booked_by_my_agency: page.is_own,
        }
    }
}

/// `2027-06-01`, and nothing else a date can be written as.
fn is_day(text: &str) -> bool {
    text.parse::<Date>().is_ok_and(|day| day.to_string() == text)
}

fn is_zero(id: &i64) -> bool {
    *id == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_is_written_in_one_way() {
        assert!(is_day("2027-06-01"));
        for text in ["", "2027-6-1", "20270601", "2027-13-01", "2027-06-01T10:00", "tomorrow"] {
            assert!(!is_day(text), "{text}");
        }
    }
}
