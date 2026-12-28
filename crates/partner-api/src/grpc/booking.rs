//! `abeds.v1.BookingService`: the booking endpoints of REST as calls.

use std::sync::Arc;

use abeds_auth::{Clients, Module, Principal};
use abeds_booking::{CreateRequest, Guest, GuestChange, QuoteRequest, RoomGuests, UpdateRequest};
use abeds_db::booking_room::{BookingRoom, RoomGuest};
use abeds_db::bookings::Filter;
use abeds_foundation::error::ApiError;
use abeds_foundation::json;
use abeds_sessionlog::Kind;
use tonic::codec::CompressionEncoding::Gzip;
use tonic::metadata::MetadataValue;
use tonic::service::interceptor::InterceptedService;
use tonic::{Request, Response, Status, async_trait};

use super::{Call, Calls, Gate, MAX_MESSAGE, Reply, status, unrecorded};
use crate::booking::{Bookings, Listing, buyer, cancel_quote, cancelled, created, itinerary, list, notices, updated};
use crate::pb;
use crate::pb::booking_service_server::{BookingService, BookingServiceServer};
use crate::session::Sessions;
use crate::v1;

pub struct Service {
    bookings: Bookings,
    calls: Calls,
}

pub fn service(
    bookings: Bookings,
    clients: &Arc<Clients>,
    sessions: &Sessions,
) -> InterceptedService<BookingServiceServer<Service>, Gate> {
    let calls = Calls(sessions.clone());
    let service = BookingServiceServer::new(Service { bookings, calls })
        .max_decoding_message_size(MAX_MESSAGE)
        .max_encoding_message_size(MAX_MESSAGE)
        .accept_compressed(Gzip)
        .send_compressed(Gzip);
    InterceptedService::new(service, Gate::new(clients, Some(Module::Booking)))
}

#[async_trait]
impl BookingService for Service {
    async fn quote(&self, request: Request<pb::QuoteRequest>) -> Result<Response<pb::QuoteResponse>, Status> {
        let quote = async |call: Call<pb::QuoteRequest>, _| {
            let buyer = buyer(&call.caller, call.recorder);
            let quote = self.bookings.quote(&buyer, call.message.into()).await?;
            let answer = pb::QuoteResponse::from(v1::booking::Quote::from(quote));
            let log = json::to_vec(&answer).unwrap_or_default();
            Ok(Reply::Whole { answer, log })
        };
        let name = "abeds.v1.BookingService/Quote";
        self.calls.run(name, Kind::Shopping, request, quote).await
    }

    async fn create(
        &self,
        request: Request<pb::CreateBookingRequest>,
    ) -> Result<Response<pb::CreateBookingResponse>, Status> {
        let mut is_replay = false;
        let create = async |call: Call<pb::CreateBookingRequest>, _| {
            let buyer = buyer(&call.caller, call.recorder);
            let booked = self.bookings.create(&buyer, call.message.into()).await?;
            is_replay = booked.is_replay;
            let answer = pb::CreateBookingResponse::from(created(booked, &call.caller));
            let log = json::to_vec(&answer).unwrap_or_default();
            Ok(Reply::Whole { answer, log })
        };
        let name = "abeds.v1.BookingService/Create";
        let mut response = self.calls.run(name, Kind::Shopping, request, create).await?;
        if is_replay {
            let metadata = response.metadata_mut();
            metadata.insert("idempotent-replay", MetadataValue::from_static("true"));
        }
        Ok(response)
    }

    async fn list(
        &self,
        request: Request<pb::ListBookingsRequest>,
    ) -> Result<Response<pb::ListBookingsResponse>, Status> {
        let list = async |wanted: pb::ListBookingsRequest, caller: &Principal| {
            let listing = Listing {
                filter: Filter {
                    client_id: None,
                    status: &wanted.status,
                    property_id: &wanted.property_id,
                    itinerary_id: &wanted.itinerary_id,
                    client_reference: &wanted.client_reference,
                    email: &wanted.email,
                    checkin_from: &wanted.checkin_from,
                    checkin_to: &wanted.checkin_to,
                    ..Filter::default()
                },
                sort: &wanted.sort,
                limit: wanted.limit.into(),
                offset: wanted.offset.into(),
            };
            let list = list(listing, caller).await?;
            Ok(pb::ListBookingsResponse {
                total: list.total as i32,
                returned: list.returned as i32,
                limit: list.limit as i32,
                offset: list.offset as i32,
                bookings: all(list.bookings),
            })
        };
        unrecorded("abeds.v1.BookingService/List", request, list).await
    }

    async fn get(&self, request: Request<pb::GetBookingRequest>) -> Result<Response<pb::Booking>, Status> {
        let get = async |wanted: pb::GetBookingRequest, caller: &Principal| {
            let itinerary_id = named(&wanted.itinerary_id)?;
            let booking = self.bookings.get(&buyer(caller, None), itinerary_id).await?;
            Ok(itinerary(booking, caller).into())
        };
        unrecorded("abeds.v1.BookingService/Get", request, get).await
    }

    async fn update(
        &self,
        request: Request<pb::UpdateBookingRequest>,
    ) -> Result<Response<pb::UpdateBookingResponse>, Status> {
        let itinerary_id = named(&request.get_ref().itinerary_id).map_err(status)?.to_owned();
        let update = async |call: Call<pb::UpdateBookingRequest>, _| {
            let buyer = buyer(&call.caller, call.recorder);
            let answered = self.bookings.update(&buyer, &itinerary_id, call.message.into()).await?;
            let answer = pb::UpdateBookingResponse::from(updated(answered, &call.caller));
            let log = json::to_vec(&answer).unwrap_or_default();
            Ok(Reply::Whole { answer, log })
        };
        let name = "abeds.v1.BookingService/Update";
        let on = Some(&*itinerary_id);
        self.calls.run_on(name, Kind::Update, on, request, update).await
    }

    async fn cancel(
        &self,
        request: Request<pb::CancelBookingRequest>,
    ) -> Result<Response<pb::CancelBookingResponse>, Status> {
        let itinerary_id = named(&request.get_ref().itinerary_id).map_err(status)?.to_owned();
        let cancel = async |call: Call<pb::CancelBookingRequest>, _| {
            let buyer = buyer(&call.caller, call.recorder);
            let rooms = rooms(&call.message.room_indexes);
            let reason = &call.message.reason;
            let answered = self.bookings.cancel(&buyer, &itinerary_id, &rooms, reason).await?;
            let answer = pb::CancelBookingResponse::from(cancelled(answered));
            let log = json::to_vec(&answer).unwrap_or_default();
            Ok(Reply::Whole { answer, log })
        };
        let name = "abeds.v1.BookingService/Cancel";
        let on = Some(&*itinerary_id);
        self.calls.run_on(name, Kind::Cancellation, on, request, cancel).await
    }

    async fn get_cancel_penalties(
        &self,
        request: Request<pb::GetCancelPenaltiesRequest>,
    ) -> Result<Response<pb::CancelPenaltiesResponse>, Status> {
        let itinerary_id = named(&request.get_ref().itinerary_id).map_err(status)?.to_owned();
        let ask = async |call: Call<pb::GetCancelPenaltiesRequest>, _| {
            let buyer = buyer(&call.caller, call.recorder);
            let rooms = rooms(&call.message.room_indexes);
            let terms = self.bookings.cancel_terms(&buyer, &itinerary_id, &rooms).await?;
            let answer = pb::CancelPenaltiesResponse::from(cancel_quote(terms));
            let log = json::to_vec(&answer).unwrap_or_default();
            Ok(Reply::Whole { answer, log })
        };
        let name = "abeds.v1.BookingService/GetCancelPenalties";
        let on = Some(&*itinerary_id);
        self.calls.run_on(name, Kind::CancelQuote, on, request, ask).await
    }

    async fn get_notifications(
        &self,
        request: Request<pb::GetBookingNotificationsRequest>,
    ) -> Result<Response<pb::GetBookingNotificationsResponse>, Status> {
        let get = async |wanted: pb::GetBookingNotificationsRequest, caller: &Principal| {
            named(&wanted.itinerary_id)?;
            let buyer = buyer(caller, None);
            let answered = self.bookings.notices(&buyer, &wanted.itinerary_id).await?;
            let list = notices(answered, wanted.itinerary_id);
            Ok(pb::GetBookingNotificationsResponse {
                itinerary_id: list.itinerary_id,
                execution_time_ms: list.execution_time_ms,
                notifications: all(list.notifications),
            })
        };
        unrecorded("abeds.v1.BookingService/GetNotifications", request, get).await
    }
}

/// The itinerary a call is about. REST has it in its path, where it cannot be missing.
pub(super) fn named(itinerary_id: &str) -> Result<&str, ApiError> {
    if itinerary_id.is_empty() {
        return Err(ApiError::invalid("itinerary_id is required").with_field("itinerary_id"));
    }
    Ok(itinerary_id)
}

impl From<pb::QuoteRequest> for QuoteRequest {
    fn from(request: pb::QuoteRequest) -> Self {
        Self {
            offer_id: request.offer_id,
            property_id: request.property_id,
            room_id: request.room_id,
            rate_id: request.rate_id,
            rate_ids: request.rate_ids,
            checkin: request.checkin,
            checkout: request.checkout,
            occupancy: request.occupancy.into(),
            currency: request.currency,
            language: String::new(),
        }
    }
}

impl From<pb::CreateBookingRequest> for CreateRequest {
    fn from(request: pb::CreateBookingRequest) -> Self {
        Self {
            property_id: request.property_id,
            room_id: request.room_id,
            rate_id: request.rate_id,
            checkin: request.checkin,
            checkout: request.checkout,
            occupancy: request.occupancy.into(),
            currency: request.currency,
            hold_token: request.hold_token,
            prebook_token: request.prebook_token,
            guest: request.guest.map(Guest::from).unwrap_or_default(),
            special_instructions: request.special_instructions,
            rooms: all(request.rooms),
            client_reference: request.client_reference,
            most: None,
        }
    }
}

impl From<pb::Guest> for Guest {
    fn from(guest: pb::Guest) -> Self {
        Self {
            first_name: guest.first_name,
            last_name: guest.last_name,
            email: guest.email,
            phone: guest.phone,
            address: Default::default(),
            title: guest.title,
            birth_date: guest.birth_date,
        }
    }
}

impl From<pb::RoomGuests> for RoomGuests {
    fn from(room: pb::RoomGuests) -> Self {
        let guests = room.guests.into_iter().map(|guest| RoomGuest {
            first_name: guest.first_name,
            last_name: guest.last_name,
            title: guest.title,
            birth_date: guest.birth_date,
        });
        Self {
            room_index: room.room_index.into(),
            guests: guests.collect(),
        }
    }
}

impl From<pb::UpdateBookingRequest> for UpdateRequest {
    fn from(request: pb::UpdateBookingRequest) -> Self {
        let guest = request.guest.map(|guest| GuestChange {
            first_name: guest.first_name,
            last_name: guest.last_name,
            email: guest.email,
            phone: guest.phone,
        });
        Self {
            guest,
            special_instructions: request.special_instructions,
        }
    }
}

impl From<v1::booking::BookingUpdated> for pb::UpdateBookingResponse {
    fn from(updated: v1::booking::BookingUpdated) -> Self {
        Self {
            success: updated.success,
            test_mode: updated.test_mode,
            itinerary_id: updated.itinerary_id,
            execution_time_ms: updated.execution_time_ms,
            booking: updated.booking.map(Into::into),
            message: updated.message,
        }
    }
}

impl From<v1::booking::BookingCancelled> for pb::CancelBookingResponse {
    fn from(cancelled: v1::booking::BookingCancelled) -> Self {
        Self {
            success: cancelled.success,
            test_mode: cancelled.test_mode,
            itinerary_id: cancelled.itinerary_id,
            status: cancelled.status,
            refund_amount: cancelled.refund_amount,
            currency: cancelled.currency,
            message: cancelled.message,
            penalty_amount: cancelled.penalty_amount,
            cancelled_room_indexes: numbers(cancelled.cancelled_room_indexes),
            rooms: all(cancelled.rooms),
            partially_cancelled: cancelled.partially_cancelled,
            active_room_count: cancelled.active_room_count.map(|count| count as i32),
            active_total_amount: cancelled.active_total_amount,
        }
    }
}

impl From<v1::booking::RoomCancellation> for pb::RoomCancellation {
    fn from(room: v1::booking::RoomCancellation) -> Self {
        Self {
            room_index: room.room_index as i32,
            status: room.status,
            refund_amount: room.refund_amount,
            penalty_amount: room.penalty_amount,
            already_cancelled: room.already_cancelled,
            cancelled_at: room.cancelled_at,
        }
    }
}

impl From<v1::booking::CancelQuote> for pb::CancelPenaltiesResponse {
    fn from(quote: v1::booking::CancelQuote) -> Self {
        Self {
            itinerary_id: quote.itinerary_id,
            currency: quote.currency,
            penalty_amount: quote.penalty_amount,
            refund_amount: quote.refund_amount,
            is_free_cancellation: quote.is_free_cancellation,
            cancel_deadline: quote.cancel_deadline,
            execution_time_ms: quote.execution_time_ms,
            message: quote.message,
            room_indexes: numbers(quote.room_indexes),
            rooms: all(quote.rooms),
        }
    }
}

impl From<v1::booking::RoomPenalty> for pb::RoomPenalty {
    fn from(room: v1::booking::RoomPenalty) -> Self {
        Self {
            room_index: room.room_index as i32,
            penalty_amount: room.penalty_amount,
            refund_amount: room.refund_amount,
            is_free_cancellation: room.is_free_cancellation,
            cancel_deadline: room.cancel_deadline,
            already_cancelled: room.already_cancelled,
        }
    }
}

impl From<v1::messaging::Notice> for pb::PropertyNotification {
    fn from(notice: v1::messaging::Notice) -> Self {
        Self {
            notification_id: notice.notification_id,
            r#type: notice.r#type,
            title: notice.title,
            content: notice.content,
            issued_at: notice.issued_at,
        }
    }
}

impl From<v1::booking::BookingCreated> for pb::CreateBookingResponse {
    fn from(created: v1::booking::BookingCreated) -> Self {
        Self {
            success: created.success,
            test_mode: created.test_mode,
            itinerary_id: created.itinerary_id,
            booking_id: created.booking_id,
            status: created.status,
            execution_time_ms: created.execution_time_ms,
            booking: created.booking.map(Into::into),
            message: created.message,
        }
    }
}

/// The amounts in our reporting currencies and the supplier have no field here.
impl From<v1::booking::Booking> for pb::Booking {
    fn from(booking: v1::booking::Booking) -> Self {
        Self {
            booking_id: booking.booking_id,
            itinerary_id: booking.itinerary_id,
            property_id: booking.property_id,
            property_name: booking.property_name,
            room_id: booking.room_id,
            room_name: booking.room_name,
            rate_plan_id: booking.rate_plan_id,
            checkin_date: booking.checkin_date,
            checkout_date: booking.checkout_date,
            nights: booking.nights as i32,
            occupancy: booking.occupancy as i32,
            status: booking.status,
            total_amount: booking.total_amount,
            currency: booking.currency,
            refundable: booking.refundable,
            guest: Some(booking.guest.into()),
            special_instructions: booking.special_instructions,
            hcn: booking.hcn,
            created_at: booking.created_at,
            updated_at: booking.updated_at,
            tax_lines: all(booking.tax_lines),
            due_at_property: booking.due_at_property,
            remarks: booking.remarks,
            room_count: booking.room_count as i32,
            rooms: all(booking.rooms),
            client_reference: booking.client_reference,
            active_total_amount: booking.active_total_amount,
            terms_links: all(booking.terms_links),
        }
    }
}

impl From<v1::booking::Guest> for pb::Guest {
    fn from(guest: v1::booking::Guest) -> Self {
        Self {
            first_name: guest.first_name,
            last_name: guest.last_name,
            email: guest.email,
            phone: guest.phone,
            title: guest.title,
            birth_date: guest.birth_date,
        }
    }
}

impl From<BookingRoom> for pb::BookingRoom {
    fn from(room: BookingRoom) -> Self {
        Self {
            room_index: room.room_index as i32,
            room_id: room.room_id,
            room_name: room.room_name,
            rate_id: room.rate_id,
            board_type: room.board_type,
            adults: room.adults as i32,
            children_ages: room.children_ages.into_iter().map(|age| age as i32).collect(),
            total_amount: room.total_amount,
            refundable: room.refundable,
            status: room.status,
            cancelled_at: room.cancelled_at,
            refund_amount: room.refund_amount,
            penalty_amount: room.penalty_amount,
            bed_type: room.bed_type,
        }
    }
}

impl From<v1::booking::Quote> for pb::QuoteResponse {
    fn from(quote: v1::booking::Quote) -> Self {
        Self {
            hold_token: quote.hold_token,
            prebook_token: quote.prebook_token,
            expires_in_sec: quote.expires_in_sec as i32,
            expires_at: quote.expires_at,
            property_id: quote.property_id,
            room_id: quote.room_id,
            rate_id: quote.rate_id,
            nightly_rate: quote.nightly_rate,
            total_rate: quote.total_rate,
            currency: quote.currency,
            refundable: quote.refundable,
            cancellation_policy: quote.cancellation_policy,
            execution_time_ms: quote.execution_time_ms,
            display_total_rate: quote.display_total_rate,
            display_currency: quote.display_currency,
            tax_lines: all(quote.tax_lines),
            taxes_and_fees: quote.taxes_and_fees,
            due_at_property: quote.due_at_property,
            total_with_taxes: quote.total_with_taxes,
            remarks: quote.remarks,
            rooms: all(quote.rooms),
            terms_links: all(quote.terms_links),
            bed_type: quote.bed_type,
        }
    }
}

impl From<v1::booking::QuoteRoom> for pb::QuoteRoom {
    fn from(room: v1::booking::QuoteRoom) -> Self {
        Self {
            room_index: room.room_index as i32,
            room_id: room.room_id,
            room_name: room.room_name,
            rate_id: room.rate_id,
            board_type: room.board_type,
            nightly_rate: room.nightly_rate,
            total_rate: room.total_rate,
            refundable: room.refundable,
            refundability: room.refundability,
            cancellation_policy: room.cancellation_policy,
            cancel_deadline: room.cancel_deadline,
            cancel_penalties: all(room.cancel_penalties),
            tax_lines: all(room.tax_lines),
            remarks: room.remarks,
            adults: room.adults as i32,
            children_ages: room.children_ages.into_iter().map(|age| age as i32).collect(),
            bed_type: room.bed_type,
        }
    }
}

impl From<v1::rate::CancelPenalty> for pb::CancelPenalty {
    fn from(penalty: v1::rate::CancelPenalty) -> Self {
        Self {
            start: penalty.start,
            end: penalty.end,
            amount: penalty.amount,
            percent: penalty.percent,
            nights: penalty.nights as i32,
            currency: penalty.currency,
        }
    }
}

impl From<v1::rate::TaxLine> for pb::TaxLine {
    fn from(line: v1::rate::TaxLine) -> Self {
        Self {
            kind: line.kind,
            name: line.name,
            description: line.description,
            amount: line.amount,
            currency: line.currency,
            included: line.included,
            local_amount: line.local_amount,
            local_currency: line.local_currency,
            r#type: line.r#type,
            category: line.category,
        }
    }
}

impl From<v1::rate::TermsLink> for pb::TermsLink {
    fn from(link: v1::rate::TermsLink) -> Self {
        Self {
            r#type: link.r#type,
            label: link.label,
            url: link.url,
        }
    }
}

fn all<From, To: std::convert::From<From>>(values: Vec<From>) -> Vec<To> {
    values.into_iter().map(To::from).collect()
}

fn rooms(indexes: &[i32]) -> Vec<i64> {
    indexes.iter().map(|index| i64::from(*index)).collect()
}

fn numbers(indexes: Vec<i64>) -> Vec<i32> {
    indexes.into_iter().map(|index| index as i32).collect()
}
