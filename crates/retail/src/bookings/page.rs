//! A booking as one user may see it.
//!
//! The chain begins at the viewer's own agency. What the agency above earns on it is not even hinted at, and somebody
//! without a view on finance sees the chain only of their own agency's bookings.

use std::collections::HashMap;

use abeds_auth::retail::{Permission, RetailPrincipal};
use abeds_booking::{Sold, schedule};
use abeds_db::bookings::{self, Booking};
use abeds_db::retail_bookings::{CANCELLED, Charge, FAILED, PENDING, RetailBooking, Room};
use abeds_db::retail_invoices::{self, Invoice};
use abeds_db::retail_payments::{self, Payment};
use abeds_foundation::json::to_raw;
use abeds_search::TaxLabels;
use abeds_search::offer::Refundability;
use jiff::SignedDuration;
use serde::Serialize;
use serde_json::value::RawValue;

use super::rooms::Active;
use super::tenant_of;
use crate::RetailService;
use crate::quote::not_blank;
use crate::taxes::{Priced, Taxes, lines_in, taxes};
use crate::terms::{AgencyTerms, CancelStep, buffer_of};

#[derive(Debug, Serialize)]
pub struct BookingPage {
    #[serde(flatten)]
    pub booking: RetailBooking,
    /// From the viewer's agency down. `None` when it is not theirs to see.
    pub chain: Option<Vec<ChainLevel>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rooms: Vec<BookedRoom>,
    /// What the viewer's agency is charged, in the currency of the booking.
    pub my_cost: f64,
    pub can_cancel: bool,
    pub can_modify: bool,
    #[serde(rename = "own_agency")]
    pub is_own: bool,
    pub invoice: Option<Invoice>,
    pub proforma_available: bool,
    /// The platform is still finding out whether the supplier booked it.
    #[serde(rename = "confirming", skip_serializing_if = "std::ops::Not::not")]
    pub is_confirming: bool,

    // Only when a room was cancelled or is under review.
    #[serde(rename = "partially_cancelled", skip_serializing_if = "std::ops::Not::not")]
    pub is_partially_cancelled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_room_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_net_total: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_sale_total: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_my_cost: Option<f64>,

    // Only on the page of a single booking.
    /// What the agency's cancellation costs from when on. Only for its own booking, and only while nothing of it is
    /// cancelled.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cancel_schedule: Option<Vec<CancelStep>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub taxes: Option<Box<RawValue>>,
    #[serde(rename = "hcn", skip_serializing_if = "String::is_empty")]
    pub hotel_confirmation_number: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub remarks: Vec<String>,
    /// The cards that paid it, and what they got back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payment: Option<Payment>,
}

#[derive(Debug, Serialize)]
pub struct ChainLevel {
    pub agency_id: i64,
    /// What the level above earns on this one. Left out for the viewer's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub percent: Option<f64>,
    pub net_total: f64,
    pub credit_currency: String,
    pub credit_amount: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub card_credit: f64,
}

#[derive(Debug, Serialize)]
pub struct BookedRoom {
    #[serde(flatten)]
    pub room: Room,
    /// The bed the guest asked for. The hotel promises none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub bed_type: String,
}

impl RetailService {
    /// The page of a single booking. What the platform knows and how it was paid are left out when they cannot be read.
    pub(super) async fn page(&self, who: &RetailPrincipal, booking: RetailBooking) -> BookingPage {
        let mut page = BookingPage::of(who, booking);
        if let Some(platform) = platform_booking(&page.booking).await {
            self.add_platform(&mut page, &platform);
        }
        add_invoices(std::slice::from_mut(&mut page)).await;
        if let Some(payment_id) = &page.booking.payment_session_id {
            let payment = retail_payments::find(payment_id).await;
            page.payment = payment.unwrap_or_else(|error| {
                tracing::error!(%error, payment_id, "a booking is shown without its card payment");
                None
            });
        }
        page
    }

    fn add_platform(&self, page: &mut BookingPage, platform: &Booking) {
        page.hotel_confirmation_number = platform.hotel_confirmation_number.trim().to_owned();
        page.remarks = not_blank(&platform.terms.remarks);
        for booked in &mut page.rooms {
            let index = booked.room.room_index;
            let room = platform.rooms.iter().find(|room| room.room_index == index);
            booked.bed_type = room.map(|room| room.bed_type.clone()).unwrap_or_default();
        }
        let booking = &page.booking;
        if page.is_own && booking.is_live() && !page.rooms.iter().any(|booked| booked.room.is_cancelled()) {
            page.cancel_schedule = self.cancel_schedule(booking, platform);
        }
        // The price of the room alone is told only for what the viewer's own agency pays.
        let net = if page.is_own { booking.net_total } else { 0.0 };
        let setup = self.search.setup();
        page.taxes = self
            .booked_taxes(&setup.tax_labels, booking, platform, net)
            .and_then(|taxes| {
                let written = to_raw(&taxes).inspect_err(|error| {
                    tracing::error!(%error, id = booking.id, "the taxes of a booking cannot be written");
                });
                written.ok()
            });
    }

    /// `None` when the platform's booking has no terms to tell it by.
    fn cancel_schedule(&self, booking: &RetailBooking, platform: &Booking) -> Option<Vec<CancelStep>> {
        let now = (self.clock)();
        let steps = schedule(Sold::from(platform), now, &|amount, from, to| {
            self.bookings.convert(amount, from, to)
        });
        if steps.is_empty() {
            return None;
        }
        let stored = SignedDuration::from_hours(booking.buffer_hours.into());
        let terms = AgencyTerms {
            steps: &steps,
            buffer: buffer_of(stored, booking.agency_deadline, booking.supplier_deadline),
        };
        let refundability = if booking.refundability == Refundability::NonRefundable.as_str() {
            Refundability::NonRefundable
        } else {
            Refundability::Refundable
        };
        Some(terms.schedule(refundability, booking.net_total, booking.sale_total, now))
    }

    /// As the supplier confirmed them, in the currency of the booking. `net` is what the reader's agency pays, or 0 for
    /// somebody who must not be told.
    pub(crate) fn booked_taxes<'a>(
        &self,
        labels: &'a TaxLabels,
        booking: &'a RetailBooking,
        platform: &'a Booking,
        net: f64,
    ) -> Option<Taxes<'a>> {
        let currency = &booking.currency;
        let convert = |amount, from: &str, to: &str| self.bookings.convert(amount, from, to);
        let lines = lines_in(currency, &platform.terms.tax_lines, &platform.currency, convert);
        let priced = Priced {
            supplier_code: &platform.supplier_code,
            labels,
            currency,
            sale: booking.sale_total,
            net,
        };
        taxes(&lines, priced)
    }
}

impl BookingPage {
    /// As a list shows it.
    pub(super) fn of(who: &RetailPrincipal, mut booking: RetailBooking) -> Self {
        let viewer = who.user.agency_id;
        let is_own = booking.agency_id == viewer;
        let mut chain = std::mem::take(&mut booking.chain);
        let own_level = chain.iter().position(|charge| charge.agency_id == viewer);
        chain.drain(..own_level.unwrap_or(chain.len()));
        let my_cost = chain.first().map_or(0.0, |own| own.net_total);

        let has_room_state = booking.rooms.iter().any(|room| !room.status.is_empty());
        let active = has_room_state.then(|| Active::of(&booking, my_cost));
        let is_partly_gone = booking.rooms.iter().any(Room::is_cancelled) && booking.status != CANCELLED;
        let sees_chain = own_level.is_some() && (is_own || who.can(Permission::ViewFinance));
        let chain = chain.into_iter().map(|charge| ChainLevel::of(charge, viewer));
        let rooms = std::mem::take(&mut booking.rooms).into_iter();
        Self {
            chain: sees_chain.then(|| chain.collect()),
            rooms: rooms
                .map(|room| BookedRoom {
                    room,
                    bed_type: String::new(),
                })
                .collect(),
            my_cost,
            can_cancel: booking.is_live() && who.can(Permission::Cancel),
            can_modify: booking.is_live() && who.can(Permission::Modify),
            is_own,
            invoice: None,
            proforma_available: has_documents(&booking),
            is_confirming: booking.followed_itinerary().is_some(),
            is_partially_cancelled: is_partly_gone,
            active_room_count: active.map(|active| active.count),
            active_net_total: active.map(|active| active.net_total),
            active_sale_total: active.map(|active| active.sale_total),
            active_my_cost: active.filter(|_| own_level.is_some()).map(|active| active.my_cost),
            cancel_schedule: None,
            taxes: None,
            hotel_confirmation_number: String::new(),
            remarks: Vec::new(),
            payment: None,
            booking,
        }
    }
}

impl ChainLevel {
    fn of(charge: Charge, viewer: i64) -> Self {
        Self {
            percent: (charge.agency_id != viewer).then_some(charge.percent),
            agency_id: charge.agency_id,
            net_total: charge.net_total,
            credit_currency: charge.credit_currency,
            credit_amount: charge.credit_amount,
            card_credit: charge.card_credit,
        }
    }
}

/// The page works without the invoices.
pub(super) async fn add_invoices(pages: &mut [BookingPage]) {
    let ids: Vec<i64> = pages.iter().map(|page| page.booking.id).collect();
    let invoices = retail_invoices::of_bookings(&ids).await.unwrap_or_else(|error| {
        tracing::error!(%error, "bookings are shown without their invoices");
        Vec::new()
    });
    let mut invoices: HashMap<i64, Invoice> = invoices.into_iter().map(|one| (one.booking_id, one)).collect();
    for page in pages {
        page.invoice = invoices.remove(&page.booking.id);
    }
}

pub(crate) async fn platform_booking(booking: &RetailBooking) -> Option<Booking> {
    let itinerary_id = booking.itinerary_id.as_deref()?;
    let found = bookings::find(itinerary_id, Some(&tenant_of(booking))).await;
    found.unwrap_or_else(|error| {
        tracing::error!(%error, itinerary_id, "a booking is shown without what the platform knows of it");
        None
    })
}

/// A supplier has accepted it, so there is something to put on paper, also when the hotel has still to say yes or it
/// was cancelled since.
pub(crate) fn has_documents(booking: &RetailBooking) -> bool {
    booking.itinerary_id.is_some() && !matches!(&*booking.status, PENDING | FAILED)
}

fn is_zero(amount: &f64) -> bool {
    *amount == 0.0
}
