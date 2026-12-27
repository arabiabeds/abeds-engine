//! What an agency does with a booking of its client, as the client itself could: cancel it, whole or by room, and ask the
//! hotel for something.
//!
//! The refund follows the terms the client was sold, and the client's credit is what gets it. A room that is cancelled
//! here says who did it.

use abeds_auth::retail::RetailPrincipal;
use abeds_booking::{Buyer, CancelTerms, Cancelled, NewChangeRequest, RoomLine};
use abeds_db::Result;
use abeds_db::retail_bookings::CANCELLED;
use abeds_foundation::error::ApiError;
use abeds_sessionlog::{Recorder, Relation};
use jiff::Timestamp;
use serde::Serialize;
use serde_json::json;
use serde_json::value::RawValue;

use super::{ApiAccess, hidden, retail_status};
use crate::RetailService;
use crate::bookings::CancelRequest;

/// What cancelling would cost now.
#[derive(Debug, Serialize)]
pub struct ApiCancelTerms {
    pub itinerary_id: String,
    pub currency: String,
    pub refund_amount: f64,
    pub penalty_amount: f64,
    pub is_free_cancellation: bool,
    pub cancel_deadline: Option<Timestamp>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub room_indexes: Vec<i64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rooms: Vec<ApiRoomTerms>,
}

#[derive(Debug, Serialize)]
pub struct ApiRoomTerms {
    pub room_index: i64,
    pub penalty_amount: f64,
    pub refund_amount: f64,
    pub is_free_cancellation: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cancel_deadline: String,
    #[serde(rename = "already_cancelled", skip_serializing_if = "std::ops::Not::not")]
    pub was_cancelled: bool,
}

#[derive(Debug, Serialize)]
pub struct ApiCancelled {
    pub itinerary_id: String,
    /// What the booking is now. It stays what it was while a room is left.
    pub status: String,
    pub currency: String,
    pub refund_amount: f64,

    // Only when rooms were cancelled one by one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub penalty_amount: Option<f64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cancelled_room_indexes: Vec<i64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rooms: Vec<ApiRoomLine>,
    #[serde(rename = "partially_cancelled", skip_serializing_if = "std::ops::Not::not")]
    pub is_partially_cancelled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_room_count: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_total_amount: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct ApiRoomLine {
    pub room_index: i64,
    pub status: &'static str,
    pub refund_amount: f64,
    pub penalty_amount: f64,
    #[serde(rename = "already_cancelled", skip_serializing_if = "std::ops::Not::not")]
    pub was_cancelled: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cancelled_at: String,
}

#[derive(Debug, Serialize)]
pub struct ApiChangeRequests {
    pub total: usize,
    pub change_requests: Vec<Box<RawValue>>,
}

impl RetailService {
    /// What [`api_cancel`](Self::api_cancel) would give back now.
    pub async fn api_cancel_terms(
        &self,
        who: &RetailPrincipal,
        recorder: Option<Recorder>,
        access: &ApiAccess,
        itinerary_id: &str,
        rooms: &[i64],
    ) -> Result<ApiCancelTerms> {
        let buyer = access.acting(who, recorder, itinerary_id).await;
        let terms = self.bookings.cancel_terms(&buyer, itinerary_id, rooms).await;
        Ok(terms.map_err(hidden)?.into())
    }

    /// Cancels the named rooms, or everything that is left.
    pub async fn api_cancel(
        &self,
        who: &RetailPrincipal,
        recorder: Option<Recorder>,
        access: &ApiAccess,
        itinerary_id: &str,
        request: CancelRequest,
    ) -> Result<ApiCancelled> {
        let buyer = access.acting(who, recorder, itinerary_id).await;
        let reason = request.reason.trim();
        let cancelled = self
            .bookings
            .cancel(&buyer, itinerary_id, &request.room_indexes, reason)
            .await;
        access.log(who, "cancel", itinerary_id, cancelled.as_ref().err());
        Ok(cancelled.map_err(hidden)?.into())
    }

    /// Asks the hotel for something small. The answer is the request as the client reads it.
    pub async fn api_request_change(
        &self,
        who: &RetailPrincipal,
        recorder: Option<Recorder>,
        access: &ApiAccess,
        itinerary_id: &str,
        request: &NewChangeRequest,
    ) -> Result<Box<RawValue>> {
        let buyer = access.acting(who, recorder, itinerary_id).await;
        let requested = self.bookings.request_change(&buyer, itinerary_id, request).await;
        access.log(who, "change_request", itinerary_id, requested.as_ref().err());
        Ok(self.bookings.as_partners_read(&requested.map_err(hidden)?.request))
    }

    pub async fn api_change_requests(&self, access: &ApiAccess, itinerary_id: &str) -> Result<ApiChangeRequests> {
        let found = self.bookings.change_requests(&access.reader(), itinerary_id).await;
        let found = found.map_err(hidden)?.requests;
        Ok(ApiChangeRequests {
            total: found.len(),
            change_requests: found
                .iter()
                .map(|request| self.bookings.as_partners_read(request))
                .collect(),
        })
    }
}

impl ApiAccess {
    /// The [`stand_in`](Self::stand_in) for something that is done to a booking. Our operators find the session by the
    /// booking and by the client.
    async fn acting(&self, who: &RetailPrincipal, recorder: Option<Recorder>, itinerary_id: &str) -> Buyer {
        if let Some(recorder) = &recorder {
            recorder.link(itinerary_id, Relation::Touched).await;
            let summary = [("api_client_id".to_owned(), json!(self.client_id))];
            recorder.summarize(summary.into_iter().collect()).await;
        }
        self.stand_in(who, recorder)
    }

    /// One line in the server's log. The key is a secret and not in it.
    pub(super) fn log(&self, who: &RetailPrincipal, action: &str, itinerary_id: &str, refusal: Option<&ApiError>) {
        let (client_id, user_id, agency_id) = (self.client_id, who.user.id, who.user.agency_id);
        match refusal {
            None => tracing::info!(
                action,
                itinerary_id,
                client_id,
                agency_id,
                user_id,
                "an agency acted for its client"
            ),
            Some(refusal) => tracing::warn!(
                %refusal,
                action,
                itinerary_id,
                client_id,
                agency_id,
                user_id,
                "an agency could not act for its client"
            ),
        }
    }
}

impl From<CancelTerms> for ApiCancelTerms {
    fn from(terms: CancelTerms) -> Self {
        Self {
            is_free_cancellation: terms.is_free(),
            cancel_deadline: terms.deadline.parse().ok(),
            room_indexes: terms.rooms.iter().map(|room| room.room_index).collect(),
            itinerary_id: terms.itinerary_id,
            currency: terms.currency,
            refund_amount: terms.refund,
            penalty_amount: terms.penalty,
            rooms: terms.rooms.into_iter().map(ApiRoomTerms::from).collect(),
        }
    }
}

impl From<RoomLine> for ApiRoomTerms {
    fn from(room: RoomLine) -> Self {
        Self {
            is_free_cancellation: room.is_free(),
            room_index: room.room_index,
            penalty_amount: room.penalty,
            refund_amount: room.refund,
            cancel_deadline: room.deadline,
            was_cancelled: room.was_cancelled,
        }
    }
}

impl From<Cancelled> for ApiCancelled {
    fn from(cancelled: Cancelled) -> Self {
        let is_over = cancelled.status.eq_ignore_ascii_case("CANCELLED");
        let status = retail_status(&cancelled.status);
        let answer = Self {
            status: status.map_or_else(|| cancelled.status.to_lowercase(), str::to_owned),
            itinerary_id: cancelled.itinerary_id,
            currency: cancelled.currency,
            refund_amount: cancelled.refund,
            penalty_amount: None,
            cancelled_room_indexes: Vec::new(),
            rooms: Vec::new(),
            is_partially_cancelled: false,
            active_room_count: None,
            active_total_amount: None,
        };
        let Some(by_room) = cancelled.by_room else {
            return answer;
        };
        let rooms = by_room.rooms.into_iter().map(|room| ApiRoomLine {
            room_index: room.room_index,
            status: CANCELLED,
            refund_amount: room.refund,
            penalty_amount: room.penalty,
            was_cancelled: room.was_cancelled,
            cancelled_at: room.cancelled_at,
        });
        Self {
            penalty_amount: Some(by_room.penalty),
            cancelled_room_indexes: by_room.newly,
            rooms: rooms.collect(),
            is_partially_cancelled: !is_over,
            active_room_count: Some(by_room.active_rooms),
            active_total_amount: Some(by_room.active_total),
            ..answer
        }
    }
}
