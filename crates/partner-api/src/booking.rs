//! What the booking endpoints of REST and gRPC share: who books, the list of bookings, and the service's
//! answers in the words of v1.

use std::sync::Arc;
use std::time::Duration;

use abeds_auth::{Mode, Principal};
use abeds_booking::{
    Address, BookingService, Buyer, CancelTerms, Cancelled, Created, Guest, Itinerary, Notices, PartnerView,
    PortalUser, Quote, Updated, active_total, tax_totals,
};
use abeds_content::failed;
use abeds_db::booking_room::BookingRoom;
use abeds_db::bookings::{self, Booking, Filter, Order};
use abeds_foundation::error::ApiError;
use abeds_foundation::json::{self, rfc3339};
use abeds_search::paging;
use abeds_search::request::calendar_day;
use abeds_search::round2;
use abeds_sessionlog::Recorder;
use jiff::civil::Date;

use crate::search::sees_suppliers;
use crate::v1;

/// What the endpoints book with.
pub type Bookings = Arc<BookingService>;

pub(crate) fn buyer(caller: &Principal, recorder: Option<Recorder>) -> Buyer {
    Buyer {
        tenant: caller.commerce_tenant(),
        client_id: match caller {
            Principal::Partner(client) => Some(client.key.clone()),
            // No client has this name, so nobody would pay for a booking and none is made.
            Principal::InternalToken(token) => Some(token.name()),
            Principal::Portal(_) => None,
        },
        portal_user: match caller {
            Principal::Portal(user) => Some(PortalUser {
                name: user.username.clone(),
                is_operator: user.is_operator(),
            }),
            _ => None,
        },
        stand_in: None,
        is_test: caller.mode() == Mode::Test,
        is_agency: false,
        recorder,
    }
}

/// A list of bookings as it was asked for. Whose bookings it shows is not for the caller to say, so a
/// `client_id` in the filter does not count.
pub(crate) struct Listing<'a> {
    pub filter: Filter<'a>,
    /// `created_asc` or `checkin_asc`. Everything else is the newest first.
    pub sort: &'a str,
    pub limit: i64,
    pub offset: i64,
}

pub(crate) async fn list(listing: Listing<'_>, caller: &Principal) -> Result<v1::booking::BookingList, ApiError> {
    let limit = paging::limit(listing.limit);
    let offset = paging::offset(listing.offset, "")?;
    let client_id = buyer(caller, None).client_id;
    let filter = Filter {
        client_id: client_id.as_deref(),
        ..listing.filter
    };
    let order = match listing.sort {
        "created_asc" => Order::Oldest,
        "checkin_asc" => Order::Arrival,
        _ => Order::Newest,
    };
    let refused = |error| list_failed(&error, &filter);
    let total = bookings::count(&filter).await.map_err(refused)?;
    let page = bookings::page(&filter, order, offset as u64, limit as u64);
    let bookings = page.await.map_err(refused)?.into_iter();
    let bookings: Vec<_> = bookings.map(|booking| shown(booking, None, caller)).collect();
    Ok(v1::booking::BookingList {
        total: total as i64,
        returned: bookings.len() as i64,
        limit,
        offset,
        bookings,
    })
}

fn list_failed(error: &abeds_db::Error, filter: &Filter<'_>) -> ApiError {
    if bookings::is_unreadable_date(error) {
        let field = match calendar_day(filter.checkin_from) {
            None if !filter.checkin_from.is_empty() => "checkin_from",
            _ => "checkin_to",
        };
        return ApiError::invalid(format!("{field} must be YYYY-MM-DD")).with_field(field);
    }
    failed("booking list failed", error)
}

impl From<Quote> for v1::booking::Quote {
    fn from(quote: Quote) -> Self {
        // Without a line nobody said anything about taxes, and a total "with taxes" would claim it.
        let mut answer = Self::default();
        if !quote.tax_lines.is_empty() {
            let taxes = tax_totals(&quote.tax_lines, &quote.currency);
            answer.taxes_and_fees = round2(taxes.all);
            answer.due_at_property = round2(taxes.due_at_property);
            answer.total_with_taxes = round2(quote.total + taxes.due_at_property);
        }
        Self {
            prebook_token: quote.token.clone(),
            hold_token: quote.token,
            expires_in_sec: quote.expires_in.as_secs(),
            expires_at: rfc3339(quote.expires_at),
            property_id: quote.property_id,
            room_id: quote.room_id,
            rate_id: quote.rate_id,
            nightly_rate: quote.nightly,
            total_rate: quote.total,
            currency: quote.currency,
            display_total_rate: quote.display_total,
            display_currency: quote.display_currency,
            refundable: quote.refundable,
            cancellation_policy: quote.cancellation_policy,
            cancel_deadline: quote.cancel_deadline,
            confirmation: quote.confirmation.as_str().to_owned(),
            tax_lines: quote.tax_lines,
            remarks: quote.remarks,
            terms_links: quote.terms_links,
            bed_type: quote.bed_type,
            test_mode: quote.is_test,
            execution_time_ms: milliseconds(quote.took),
            rooms: quote.rooms.into_iter().map(Into::into).collect(),
            ..answer
        }
    }
}

/// The supplier's own rate code stays behind.
impl From<BookingRoom> for v1::booking::QuoteRoom {
    fn from(room: BookingRoom) -> Self {
        Self {
            room_index: room.room_index,
            room_id: room.room_id,
            room_name: room.room_name,
            rate_id: room.rate_id,
            board_type: room.board_type,
            bed_type: room.bed_type,
            nightly_rate: round2(room.nightly_amount),
            total_rate: round2(room.total_amount),
            refundable: room.refundable,
            refundability: room.refundability,
            cancellation_policy: room.cancellation_policy,
            cancel_deadline: room.cancel_deadline,
            cancel_penalties: room.cancel_penalties,
            tax_lines: room.tax_lines,
            remarks: room.remarks,
            adults: room.adults,
            children_ages: room.children_ages,
        }
    }
}

/// What an event is about, as its client reads it when it asks for it.
pub const PARTNER_VIEW: PartnerView = PartnerView {
    booking: |booking| {
        let booking = v1::booking::Booking::from(booking.clone()).without_supplier();
        json::to_raw(&booking).expect("a booking is plain data")
    },
    change_request: |request| {
        let request = v1::change::ChangeRequest::from(request.clone());
        json::to_raw(&request).expect("a change request is plain data")
    },
};

/// The answer to a create, as this caller may see it.
pub(crate) fn created(created: Created, caller: &Principal) -> v1::booking::BookingCreated {
    let is_test = created.test_guest.is_some();
    let booking = shown(created.booking, created.test_guest, caller);
    v1::booking::BookingCreated {
        success: true,
        test_mode: is_test,
        itinerary_id: booking.itinerary_id.clone(),
        booking_id: booking.booking_id.clone(),
        status: booking.status.clone(),
        execution_time_ms: milliseconds(created.took),
        booking: Some(booking),
        message: created.message.to_owned(),
    }
}

/// A booking as this caller may see it.
pub(crate) fn itinerary(itinerary: Itinerary, caller: &Principal) -> v1::booking::Booking {
    v1::booking::Booking {
        replaces: itinerary.links.replaces,
        replaced_by: itinerary.links.replaced_by,
        ..shown(itinerary.booking, itinerary.test_guest, caller)
    }
}

pub(crate) fn updated(updated: Updated, caller: &Principal) -> v1::booking::BookingUpdated {
    let booking = itinerary(updated.itinerary, caller);
    v1::booking::BookingUpdated {
        success: true,
        test_mode: updated.is_test,
        itinerary_id: booking.itinerary_id.clone(),
        execution_time_ms: milliseconds(updated.took),
        booking: Some(booking),
        message: updated.message,
    }
}

pub(crate) fn cancelled(cancelled: Cancelled) -> v1::booking::BookingCancelled {
    let answer = v1::booking::BookingCancelled {
        success: true,
        test_mode: cancelled.is_test,
        itinerary_id: cancelled.itinerary_id,
        status: cancelled.status,
        refund_amount: cancelled.refund,
        currency: cancelled.currency,
        execution_time_ms: milliseconds(cancelled.took),
        message: cancelled.message,
        ..Default::default()
    };
    let Some(by_room) = cancelled.by_room else {
        return answer;
    };
    let rooms = by_room.rooms.into_iter().map(|room| v1::booking::RoomCancellation {
        room_index: room.room_index,
        status: "CANCELLED".to_owned(),
        refund_amount: room.refund,
        penalty_amount: room.penalty,
        already_cancelled: room.was_cancelled,
        cancelled_at: room.cancelled_at,
    });
    v1::booking::BookingCancelled {
        penalty_amount: Some(by_room.penalty),
        cancelled_room_indexes: by_room.newly,
        rooms: rooms.collect(),
        partially_cancelled: !answer.status.eq_ignore_ascii_case("CANCELLED"),
        active_room_count: Some(by_room.active_rooms),
        active_total_amount: Some(by_room.active_total),
        ..answer
    }
}

pub(crate) fn cancel_quote(terms: CancelTerms) -> v1::booking::CancelQuote {
    let is_free_cancellation = terms.is_free();
    let rooms = terms.rooms.into_iter().map(|room| v1::booking::RoomPenalty {
        is_free_cancellation: room.is_free(),
        room_index: room.room_index,
        penalty_amount: room.penalty,
        refund_amount: room.refund,
        cancel_deadline: room.deadline,
        already_cancelled: room.was_cancelled,
    });
    let rooms: Vec<_> = rooms.collect();
    v1::booking::CancelQuote {
        itinerary_id: terms.itinerary_id,
        currency: terms.currency,
        penalty_amount: terms.penalty,
        refund_amount: terms.refund,
        is_free_cancellation,
        cancel_deadline: terms.deadline,
        execution_time_ms: milliseconds(terms.took),
        message: terms.message,
        room_indexes: rooms.iter().map(|room| room.room_index).collect(),
        rooms,
    }
}

pub(crate) fn notices(notices: Notices, itinerary_id: String) -> v1::messaging::NoticeList {
    let issued_at = rfc3339(notices.issued_at);
    let notifications = notices.notices.into_iter().map(|notice| v1::messaging::Notice {
        notification_id: notice.id,
        r#type: notice.kind.to_owned(),
        title: notice.title.to_owned(),
        content: notice.content,
        issued_at: issued_at.clone(),
    });
    v1::messaging::NoticeList {
        itinerary_id,
        execution_time_ms: milliseconds(notices.took),
        notifications: notifications.collect(),
    }
}

/// `test_guest` has what a stored booking does not keep of its guest.
fn shown(booking: Booking, test_guest: Option<Guest>, caller: &Principal) -> v1::booking::Booking {
    let mut booking = v1::booking::Booking::from(booking);
    if let Some(guest) = test_guest {
        let v1::booking::Guest {
            address,
            title,
            birth_date,
            ..
        } = guest.into();
        (booking.guest.address, booking.guest.title, booking.guest.birth_date) = (address, title, birth_date);
    }
    if sees_suppliers(caller) {
        booking
    } else {
        booking.without_supplier()
    }
}

pub(crate) fn milliseconds(took: Duration) -> i64 {
    took.as_millis().try_into().unwrap_or(i64::MAX)
}

pub(crate) fn nights(checkin: Date, checkout: Date) -> i64 {
    checkout.duration_since(checkin).as_hours() / 24
}

impl v1::booking::Booking {
    /// Takes out who supplies the booking, and the supplier's own rate codes with it.
    fn without_supplier(mut self) -> Self {
        self.supplier_id = None;
        self.supplier_code.clear();
        self.rate_plan_id.clear();
        for room in &mut self.rooms {
            room.rate_plan_id.clear();
        }
        self
    }
}

/// With the supplier. A partner must not see it.
impl From<Booking> for v1::booking::Booking {
    fn from(booking: Booking) -> Self {
        let taxes = tax_totals(&booking.terms.tax_lines, &booking.currency);
        Self {
            nights: nights(booking.checkin, booking.checkout),
            active_total_amount: active_total(&booking),
            due_at_property: round2(taxes.due_at_property),
            booking_id: booking.booking_id,
            itinerary_id: booking.itinerary_id,
            property_id: booking.property_id,
            property_name: booking.property_name,
            room_id: booking.room_id,
            room_name: booking.room_name,
            rate_plan_id: booking.rate_id,
            checkin_date: booking.checkin.to_string(),
            checkout_date: booking.checkout.to_string(),
            occupancy: booking.adults,
            room_count: booking.room_count,
            status: booking.status,
            total_amount: booking.total,
            currency: booking.currency,
            sale_sar: booking.sale_sar,
            sale_to_sar_rate: booking.sale_to_sar_rate,
            sale_usd: booking.sale_usd,
            sale_to_usd_rate: booking.sale_to_usd_rate,
            sale_eur: booking.sale_eur,
            sale_to_eur_rate: booking.sale_to_eur_rate,
            refundable: booking.refundable,
            guest: v1::booking::Guest {
                first_name: booking.guest_first_name,
                last_name: booking.guest_last_name,
                email: booking.guest_email,
                phone: booking.guest_phone,
                ..Default::default()
            },
            special_instructions: booking.special_instructions,
            hcn: booking.hotel_confirmation_number,
            supplier_id: booking.supplier_id,
            supplier_code: booking.supplier_code,
            created_at: rfc3339(booking.created_at),
            updated_at: rfc3339(booking.updated_at),
            request_session_id: booking.session_id,
            replaces: String::new(),
            replaced_by: String::new(),
            tax_lines: booking.terms.tax_lines,
            remarks: booking.terms.remarks,
            terms_links: booking.terms.terms_links,
            rooms: booking.rooms,
            client_reference: booking.client_reference,
        }
    }
}

impl From<Guest> for v1::booking::Guest {
    fn from(guest: Guest) -> Self {
        let Address {
            line1,
            city,
            state_province,
            postal_code,
            country_code,
        } = guest.address;
        Self {
            first_name: guest.first_name,
            last_name: guest.last_name,
            email: guest.email,
            phone: guest.phone,
            address: v1::booking::BillingAddress {
                line1,
                city,
                state_province,
                postal_code,
                country_code,
            },
            title: guest.title,
            birth_date: guest.birth_date,
        }
    }
}
