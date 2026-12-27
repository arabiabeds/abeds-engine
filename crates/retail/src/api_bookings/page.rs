//! A booking of an API client in the words of the retail site.
//!
//! The prices, the terms and the times are the client's own. Neither the supplier nor the titles and birth dates of the
//! guests are on it.

use abeds_auth::retail::{Permission, RetailPrincipal};
use abeds_booking::active_total;
use abeds_db::booking_room::{BookingRoom, CancelPenalty};
use abeds_db::bookings::Booking;
use abeds_db::retail_bookings::CANCELLED;
use abeds_foundation::json::{rfc3339, to_raw};
use abeds_search::TaxLabels;
use abeds_search::offer::{Refundability, TaxLine};
use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use serde::Serialize;
use serde_json::value::RawValue;

use super::retail_status;
use crate::RetailService;
use crate::quote::not_blank;
use crate::taxes::{Priced, Taxes, taxes};

#[derive(Debug, Serialize)]
pub struct ApiBooking {
    /// Always `api`. The site lists these beside its own bookings.
    pub channel: &'static str,
    pub itinerary_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub client_reference: String,
    pub status: String,
    pub property_id: String,
    pub hotel_name: String,
    /// This and the board are those of the first room.
    pub room_name: String,
    pub board_type: String,
    pub checkin: Date,
    pub checkout: Date,
    pub nights: i32,
    pub adults: i64,
    pub room_count: i64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rooms: Vec<ApiRoom>,
    pub guest_first_name: String,
    pub guest_last_name: String,
    pub guest_email: String,
    pub guest_phone: String,
    pub special_requests: String,
    pub currency: String,
    pub total_amount: f64,
    /// Without the cancelled rooms, once there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_total_amount: Option<f64>,
    pub refundability: &'static str,
    /// The earliest of the rooms that are left.
    pub cancel_deadline: Option<Timestamp>,
    #[serde(rename = "partially_cancelled", skip_serializing_if = "std::ops::Not::not")]
    pub is_partially_cancelled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_room_count: Option<usize>,
    #[serde(rename = "hcn", skip_serializing_if = "String::is_empty")]
    pub hotel_confirmation_number: String,
    pub created_at: String,
    pub updated_at: String,
    pub can_cancel: bool,
    pub can_modify: bool,
    pub voucher_available: bool,

    // Only on the page of a single booking.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub remarks: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub taxes: Option<Box<RawValue>>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub replaces: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub replaced_by: String,
}

#[derive(Debug, Serialize)]
pub struct ApiRoom {
    /// Counted from 0.
    pub room_index: i64,
    pub room_name: String,
    pub board_type: String,
    pub adults: i64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children_ages: Vec<i64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub guests: Vec<ApiGuest>,
    pub total_amount: f64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub refundability: String,
    pub refundable: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cancellation_policy: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cancel_deadline: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cancel_penalties: Vec<CancelPenalty>,
    /// `cancelled`, or left out.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub status: &'static str,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cancelled_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refund_amount: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub penalty_amount: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct ApiGuest {
    pub first_name: String,
    pub last_name: String,
}

impl RetailService {
    /// As a list shows it.
    pub(super) fn api_page(&self, who: &RetailPrincipal, booking: Booking) -> ApiBooking {
        let today = (self.clock)().to_zoned_datetime(TimeZone::UTC).date();
        let status = retail_status(&booking.status);
        let is_live = is_live(&booking);
        let gone = booking.rooms.iter().filter(|room| is_gone(room)).count();
        ApiBooking {
            channel: "api",
            nights: nights(booking.checkin, booking.checkout),
            adults: adults_of(&booking),
            board_type: board_of(&booking).to_owned(),
            active_total_amount: active_total(&booking),
            refundability: refundability_of(&booking).as_str(),
            cancel_deadline: deadline_of(&booking),
            is_partially_cancelled: gone > 0 && !booking.is_cancelled(),
            active_room_count: (gone > 0).then(|| booking.rooms.len() - gone),
            hotel_confirmation_number: booking.hotel_confirmation_number.trim().to_owned(),
            created_at: rfc3339(booking.created_at),
            updated_at: rfc3339(booking.updated_at),
            can_cancel: is_live && who.can(Permission::Cancel),
            can_modify: is_live && who.can(Permission::Modify) && today <= booking.checkout,
            voucher_available: status.is_some(),
            status: status.map_or_else(|| booking.status.to_lowercase(), str::to_owned),
            remarks: Vec::new(),
            taxes: None,
            replaces: String::new(),
            replaced_by: String::new(),
            itinerary_id: booking.itinerary_id,
            client_reference: booking.client_reference,
            property_id: booking.property_id,
            hotel_name: booking.property_name,
            room_name: booking.room_name,
            checkin: booking.checkin,
            checkout: booking.checkout,
            room_count: booking.room_count,
            guest_first_name: booking.guest_first_name,
            guest_last_name: booking.guest_last_name,
            guest_email: booking.guest_email,
            guest_phone: booking.guest_phone,
            special_requests: booking.special_instructions,
            currency: booking.currency,
            total_amount: booking.total,
            rooms: booking.rooms.into_iter().map(ApiRoom::from).collect(),
        }
    }

    /// With what only the page of a single booking has.
    pub(super) fn api_page_in_full(&self, who: &RetailPrincipal, booking: Booking) -> ApiBooking {
        let setup = self.search.setup();
        let taxes = taxes_of(&setup.tax_labels, &booking).and_then(|taxes| {
            let written = to_raw(&taxes).inspect_err(|error| {
                tracing::error!(%error, id = booking.itinerary_id, "the taxes of a booking cannot be written");
            });
            written.ok()
        });
        let remarks = not_blank(&booking.terms.remarks);
        ApiBooking {
            taxes,
            remarks,
            ..self.api_page(who, booking)
        }
    }
}

/// Each in the currency it was booked in. The total is the client's too, so nothing is converted here.
pub(super) fn taxes_of<'a>(labels: &'a TaxLabels, booking: &'a Booking) -> Option<Taxes<'a>> {
    let lines: Vec<_> = booking.terms.tax_lines.iter().map(TaxLine::from).collect();
    let priced = Priced {
        supplier_code: &booking.supplier_code,
        labels,
        currency: &booking.currency,
        sale: booking.total,
        net: 0.0,
    };
    taxes(&lines, priced)
}

impl From<BookingRoom> for ApiRoom {
    fn from(room: BookingRoom) -> Self {
        let guests = room.guests.iter().map(|guest| ApiGuest {
            first_name: guest.first_name.clone(),
            last_name: guest.last_name.clone(),
        });
        Self {
            guests: guests.collect(),
            status: room_status(&room),
            room_index: room.room_index,
            room_name: room.room_name,
            board_type: room.board_type,
            adults: room.adults,
            children_ages: room.children_ages,
            total_amount: room.total_amount,
            refundability: room.refundability,
            refundable: room.refundable,
            cancellation_policy: room.cancellation_policy,
            cancel_deadline: room.cancel_deadline,
            cancel_penalties: room.cancel_penalties,
            cancelled_at: room.cancelled_at,
            refund_amount: room.refund_amount,
            penalty_amount: room.penalty_amount,
        }
    }
}

pub(super) fn is_live(booking: &Booking) -> bool {
    matches!(&*booking.status, "CONFIRMED" | "PENDING")
}

fn is_gone(room: &BookingRoom) -> bool {
    room.status == "CANCELLED"
}

pub(super) fn room_status(room: &BookingRoom) -> &'static str {
    if is_gone(room) { CANCELLED } else { "" }
}

pub(super) fn board_of(booking: &Booking) -> &str {
    booking.rooms.first().map_or("", |room| &room.board_type)
}

pub(crate) fn nights(checkin: Date, checkout: Date) -> i32 {
    checkin.until(checkout).map_or(0, |stay| stay.get_days())
}

/// The booking's own number is that of its first room.
pub(super) fn adults_of(booking: &Booking) -> i64 {
    let adults = booking.rooms.iter().map(|room| room.adults).sum();
    if adults > 0 { adults } else { booking.adults }
}

fn rooms_that_count(booking: &Booking) -> Vec<&BookingRoom> {
    let left: Vec<_> = booking.rooms.iter().filter(|room| !is_gone(room)).collect();
    if left.is_empty() {
        booking.rooms.iter().collect()
    } else {
        left
    }
}

/// Of the rooms that are left, or of all when none is.
pub(super) fn refundability_of(booking: &Booking) -> Refundability {
    let rooms = rooms_that_count(booking);
    if rooms.is_empty() {
        return if booking.refundable {
            Refundability::Refundable
        } else {
            Refundability::NonRefundable
        };
    }
    let partially = Refundability::PartiallyRefundable;
    if rooms.iter().any(|room| room.refundability == partially.as_str()) {
        return partially;
    }
    let keeps_all = |room: &&&BookingRoom| match &*room.refundability {
        "" => !room.refundable,
        state => state == Refundability::NonRefundable.as_str(),
    };
    match rooms.iter().filter(keeps_all).count() {
        0 => Refundability::Refundable,
        kept if kept == rooms.len() => Refundability::NonRefundable,
        _ => partially,
    }
}

pub(super) fn deadline_of(booking: &Booking) -> Option<Timestamp> {
    let left = booking.rooms.iter().filter(|room| !is_gone(room));
    left.filter_map(|room| room.cancel_deadline.parse().ok()).min()
}
