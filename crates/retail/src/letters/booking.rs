//! What a letter about a booking says.

use abeds_db::bookings::Booking;
use abeds_db::retail_bookings::{ON_REQUEST, RetailBooking};
use abeds_search::offer::Refundability;
use laravel::lang;
use serde::{Deserialize, Serialize};

use super::Text;
use crate::bookings::rooms::Active;
use crate::taxes::Taxes;
use crate::wording::{
    at_the_hotel, day, every_room, guest_of, itinerary_of, legal_notice, moment, numbered, only_bed, what_is_left,
    whole, with_cents,
};

/// What happened to a booking. The rest is read from the booking when the letter is written.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) enum News {
    /// It is made, whether or not the hotel still has to say yes.
    Made,
    /// The hotel has said yes.
    Answered,
    /// Nobody knew for a while whether it was made, and it was not.
    Failed,
    /// It takes the place of the booking with this itinerary, which is cancelled.
    Changed { replaced: String },
    /// All of it. The cards have got back this much, or whatever they have by now when it went room by room: the
    /// agency's own refund is that of all its rooms too.
    Cancelled { refunded_to_cards: Option<f64> },
    /// These rooms are cancelled and others are left. The refunds are those of these rooms.
    RoomsCancelled {
        rooms: Vec<i64>,
        refund: f64,
        refunded_to_cards: f64,
    },
    /// Somebody sends its voucher to the guest.
    Voucher,
}

#[derive(Serialize)]
pub(super) struct Row {
    /// Empty for a sentence that stands for itself.
    name: String,
    value: String,
}

impl Row {
    pub fn new(name: String, value: impl Into<String>) -> Self {
        let value = value.into();
        Self { name, value }
    }

    pub fn as_line(&self) -> String {
        let Self { name, value } = self;
        if name.is_empty() {
            format!("{value}\n")
        } else {
            format!("{name}: {value}\n")
        }
    }
}

impl News {
    /// What the journal calls it.
    pub fn kind(&self, booking: &RetailBooking) -> &'static str {
        match self {
            Self::Made if booking.status == ON_REQUEST => "booking_on_request",
            Self::Made => "booking_confirmed",
            Self::Answered => "booking_supplier_confirmed",
            Self::Failed => "booking_failed",
            Self::Changed { .. } => "booking_changed",
            Self::Cancelled { .. } => "booking_cancelled",
            Self::RoomsCancelled { .. } => "booking_rooms_cancelled",
            Self::Voucher => "voucher_shared",
        }
    }

    /// Whether it brings the voucher and lists the taxes, which Expedia demands of a confirmation.
    pub fn is_confirmation(&self) -> bool {
        matches!(self, Self::Made | Self::Answered | Self::Changed { .. })
    }

    pub(super) fn text(
        &self,
        booking: &RetailBooking,
        platform: Option<&Booking>,
        taxes: Option<&Taxes<'_>>,
        refunded_to_cards: f64,
        language: &str,
    ) -> Text {
        let mut rows = stay(booking, platform);
        if let Some(taxes) = taxes {
            rows.extend(price(booking, taxes, language));
        }
        rows.extend(self.refunds(booking, refunded_to_cards));
        let (hotel, arrival) = (&booking.hotel_name, day(booking.checkin));
        Text {
            subject: format!("{}: {hotel}, {arrival}", self.headline(booking)),
            intro: self.intro(booking),
            rows,
            notice: taxes.and_then(|taxes| legal_notice(taxes.notice)),
        }
    }

    fn headline(&self, booking: &RetailBooking) -> String {
        match self {
            Self::Made if booking.status == ON_REQUEST => lang::get!("Booking received, awaiting the hotel"),
            Self::Made => lang::get!("Booking confirmed"),
            Self::Answered => lang::get!("The hotel confirmed your booking"),
            Self::Failed => lang::get!("Booking could not be made"),
            Self::Changed { .. } => lang::get!("Booking changed"),
            Self::Cancelled { .. } => lang::get!("Booking cancelled"),
            Self::RoomsCancelled { .. } => lang::get!("Rooms cancelled"),
            Self::Voucher => lang::get!("Your hotel voucher"),
        }
    }

    fn intro(&self, booking: &RetailBooking) -> String {
        match self {
            Self::Made if booking.status == ON_REQUEST => lang::get!(
                "Your booking was received and is waiting for the hotel's confirmation. A voucher marked as awaiting confirmation is attached; we will let you know as soon as the hotel confirms it."
            ),
            Self::Made => lang::get!("Your booking is confirmed. The voucher is attached."),
            Self::Answered => lang::get!("The hotel has confirmed your booking. The voucher is attached."),
            Self::Failed => lang::get!(
                "We could not confirm this booking with the hotel, so it was not made. Nothing is charged: the reserved amount (credit or card authorisation) has been released. Please search again to book this stay."
            ),
            Self::Changed { replaced } => lang::get!(
                "Your booking was changed: the new booking below replaces booking :number, which has been cancelled.",
                number = replaced
            ),
            Self::Cancelled { .. } => lang::get!("Your booking has been cancelled."),
            Self::RoomsCancelled { .. } => {
                lang::get!("Some rooms of your booking have been cancelled. The other rooms stay booked.")
            }
            Self::Voucher => lang::get!("Please find your hotel voucher attached. Present it at check-in."),
        }
    }

    /// Refunds have cents, unlike prices: they are parts of a price.
    fn refunds(&self, booking: &RetailBooking, refunded_to_cards: f64) -> Vec<Row> {
        let price = |amount| format!("{} {}", with_cents(amount), booking.currency);
        let to_the_agency = |amount| Row::new(lang::get!("Refund to your agency"), price(amount));
        let to_the_cards = |amount| {
            let is_owed = booking.is_paid_by_card();
            is_owed.then(|| Row::new(lang::get!("Refund to the customer's card(s)"), price(amount)))
        };
        match self {
            Self::Cancelled { .. } => {
                let mut rows = vec![to_the_agency(booking.agency_refund.unwrap_or_default())];
                rows.extend(to_the_cards(refunded_to_cards));
                rows
            }
            Self::RoomsCancelled {
                rooms,
                refund,
                refunded_to_cards,
            } => {
                let named = |index: &i64| {
                    let room = booking.rooms.iter().find(|room| room.room_index == *index);
                    let name = room.map_or("", |room| &room.room_name);
                    match name {
                        "" => numbered(*index),
                        name => format!("{}: {name}", numbered(*index)),
                    }
                };
                let names: Vec<String> = rooms.iter().map(named).collect();
                let mut rows = vec![
                    Row::new(lang::get!("Cancelled rooms"), names.join("; ")),
                    to_the_agency(*refund),
                ];
                rows.extend(to_the_cards(*refunded_to_cards));
                let left = Active::of(booking, 0.0).net_total;
                rows.push(Row::new(
                    lang::get!("Your agency's total for the remaining rooms"),
                    price(left),
                ));
                rows
            }
            _ => Vec::new(),
        }
    }
}

/// Which booking it is. One that was cancelled whole lists the rooms it had, any other those that are left.
pub(super) fn stay(booking: &RetailBooking, platform: Option<&Booking>) -> Vec<Row> {
    let (arrival, departure) = (day(booking.checkin), day(booking.checkout));
    let nights = format!("{} {}", booking.nights, lang::get!("nights"));
    let mut rows = vec![
        Row::new(lang::get!("Booking reference"), itinerary_of(booking)),
        Row::new(lang::get!("Hotel"), &*booking.hotel_name),
        Row::new(lang::get!("Dates"), format!("{arrival} – {departure} ({nights})")),
    ];
    let left = what_is_left(booking);
    if left.rooms.len() > 1 {
        let every = every_room(&left, platform).into_iter();
        rows.extend(every.map(|(name, value)| Row { name, value }));
    } else if !left.room_name.is_empty() {
        rows.push(Row::new(lang::get!("Room"), &*left.room_name));
        rows.extend(only_bed(&left, platform).map(|bed| Row::new(lang::get!("Bed type"), bed)));
    }
    rows.push(Row::new(lang::get!("Guest"), guest_of(booking)));
    rows.extend(cancellation(booking).map(|terms| Row::new(String::new(), terms)));
    rows
}

/// What the customer pays: the supplier's own taxes, and the price of the room is what is left of the total.
fn price(booking: &RetailBooking, taxes: &Taxes<'_>, language: &str) -> Vec<Row> {
    let mut rows = Vec::new();
    let in_all = |amount| format!("{} {}", with_cents(amount), taxes.currency);
    if !taxes.included.is_empty() {
        if taxes.room_price > 0.0 {
            rows.push(Row::new(lang::get!("Room price"), in_all(taxes.room_price)));
        }
        let name = lang::get!("Taxes and fees (included in the price)");
        rows.push(Row::new(name, in_all(taxes.included_total)));
        for item in taxes.shown_one_by_one() {
            let amount = format!("{} {}", with_cents(item.amount), item.currency);
            rows.push(Row::new(format!("· {}", item.name_in(language)), amount));
        }
    }
    let total = format!("{} {}", whole(booking.sale_total), booking.currency);
    rows.push(Row::new(lang::get!("Total"), total));
    if !taxes.at_property.is_empty() {
        let note = lang::get!("Not included in the total; the guest pays these to the hotel.");
        rows.push(Row::new(lang::get!("Payable at the hotel"), note));
        for item in &taxes.at_property {
            rows.push(Row::new(format!("· {}", item.name_in(language)), at_the_hotel(item)));
        }
    }
    rows
}

/// The agency's terms in a few words, or nothing when nobody stated any.
fn cancellation(booking: &RetailBooking) -> Option<String> {
    let is = |refundability: Refundability| booking.refundability == refundability.as_str();
    let until = booking.agency_deadline.map(moment);
    match until {
        _ if is(Refundability::NonRefundable) => Some(lang::get!("Non-refundable")),
        Some(until) if is(Refundability::PartiallyRefundable) => Some(lang::get!(
            "Free cancellation until :until (UTC), then partially refundable",
            until = until
        )),
        // Its first penalty counted from the start, so it was never free.
        None if is(Refundability::PartiallyRefundable) && booking.supplier_deadline.is_some() => {
            Some(lang::get!("Partially refundable from booking"))
        }
        Some(until) => Some(lang::get!("Free cancellation until :until (UTC)", until = until)),
        None => None,
    }
}
