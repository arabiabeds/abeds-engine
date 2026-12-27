//! The service's answers about changes of a booking in the words of v1.

use abeds_auth::Principal;
use abeds_booking::{ChangePreview, ChangeRequested, ChangeRequests, Changed, Changes, NewStay};
use abeds_db::booking_changes;
use abeds_db::bookings::Booking;
use abeds_db::change_requests;
use abeds_foundation::json::rfc3339;
use abeds_search::round2;

use crate::booking::{cancelled, itinerary, milliseconds, nights};
use crate::v1;
use crate::v1::change::{
    BookingChanged, Change, ChangeCancellationCost, ChangeList, ChangeNewStay, ChangeOldBooking, ChangeRefusal,
    ChangeRequest, ChangeRequestGuest, ChangeRequestList,
};

/// The one way there is to change a booking: a new one takes its place.
const REBOOK: &str = "rebook";

impl From<ChangePreview> for v1::change::ChangePreview {
    fn from(preview: ChangePreview) -> Self {
        let refusals = preview.refusals.into_iter().map(|refusal| ChangeRefusal {
            code: refusal.code.to_owned(),
            message: refusal.message,
        });
        let refusal_reasons: Vec<_> = refusals.collect();
        Self {
            itinerary_id: preview.old.itinerary_id.clone(),
            test_mode: preview.is_test,
            kind: REBOOK.to_owned(),
            currency: preview.old.currency.clone(),
            old_booking: preview.old.into(),
            new_stay: preview.new.into(),
            cancellation_cost: ChangeCancellationCost {
                is_free_cancellation: preview.cancellation.is_free(),
                penalty_amount: preview.cancellation.penalty,
                refund_amount: preview.cancellation.refund,
                currency: preview.cancellation.currency,
                cancel_deadline: preview.cancellation.deadline,
            },
            new_total: preview.new_total,
            difference: preview.difference,
            fx_indicative: preview.is_indicative,
            eligible: refusal_reasons.is_empty(),
            refusal_reasons,
            guard_enforced: preview.is_enforced,
            execution_time_ms: milliseconds(preview.took),
            message: preview.message,
        }
    }
}

impl From<Booking> for ChangeOldBooking {
    fn from(old: Booking) -> Self {
        Self {
            nights: nights(old.checkin, old.checkout),
            itinerary_id: old.itinerary_id,
            status: old.status,
            property_id: old.property_id,
            property_name: old.property_name,
            room_name: old.room_name,
            checkin: old.checkin.to_string(),
            checkout: old.checkout.to_string(),
            occupancy: old.adults,
            room_count: old.room_count,
            total_amount: old.total,
            currency: old.currency,
            refundable: old.refundable,
        }
    }
}

/// The supplier's own rate codes stay behind.
impl From<NewStay> for ChangeNewStay {
    fn from(new: NewStay) -> Self {
        let rooms = new.rooms.iter().cloned().map(|mut room| {
            room.nightly_amount = round2(room.nightly_amount);
            room.total_amount = round2(room.total_amount);
            room.rate_plan_id.clear();
            room
        });
        Self {
            rooms: rooms.collect(),
            property_id: new.shown_property().to_owned(),
            nights: nights(new.checkin, new.checkout),
            room_id: new.room_id,
            checkin: new.checkin.to_string(),
            checkout: new.checkout.to_string(),
            occupancy: new.adults.into(),
            room_count: new.room_count as i64,
            total_amount: round2(new.total),
            currency: new.currency,
            refundable: new.refundable,
            confirmation: new.confirmation.as_str().to_owned(),
            expires_at: rfc3339(new.expires_at),
        }
    }
}

/// The answer to a change that was made, as this caller may see it.
pub(crate) fn changed(changed: Changed, caller: &Principal) -> BookingChanged {
    BookingChanged {
        success: true,
        test_mode: changed.is_test,
        change_id: changed.change_id,
        kind: REBOOK.to_owned(),
        status: changed.status.to_owned(),
        itinerary_id: changed.old.booking.itinerary_id.clone(),
        new_itinerary_id: changed.new_itinerary_id,
        new_booking: changed.new.map(|new| itinerary(new, caller)),
        old_booking: Some(itinerary(changed.old, caller)),
        cancellation: changed.cancellation.map(cancelled),
        execution_time_ms: milliseconds(changed.took),
        message: changed.message,
    }
}

pub(crate) fn changes(changes: Changes, itinerary_id: &str) -> ChangeList {
    ChangeList {
        itinerary_id: itinerary_id.trim().to_owned(),
        total: changes.changes.len() as i64,
        changes: changes.changes.into_iter().map(Into::into).collect(),
        execution_time_ms: milliseconds(changes.took),
    }
}

impl From<booking_changes::Change> for Change {
    fn from(change: booking_changes::Change) -> Self {
        Self {
            change_id: change.change_id,
            kind: change.kind,
            status: change.status,
            old_itinerary_id: change.old_itinerary_id,
            new_itinerary_id: change.new_itinerary_id,
            old_total: change.old_total,
            old_currency: change.old_currency,
            new_total: change.new_total,
            new_currency: change.new_currency,
            refund_amount: change.refund,
            penalty_amount: change.penalty,
            created_at: rfc3339(change.created_at),
            completed_at: change.completed_at.map(rfc3339).unwrap_or_default(),
        }
    }
}

impl From<ChangeRequested> for v1::change::ChangeRequested {
    fn from(requested: ChangeRequested) -> Self {
        let request = ChangeRequest::from(requested.request);
        Self {
            success: true,
            test_mode: requested.is_test,
            change_request_id: request.change_request_id.clone(),
            itinerary_id: request.itinerary_id.clone(),
            status: request.status.clone(),
            channel: request.channel.clone(),
            change_request: request,
            execution_time_ms: milliseconds(requested.took),
            message: requested.message,
        }
    }
}

pub(crate) fn change_requests(requests: ChangeRequests, itinerary_id: &str) -> ChangeRequestList {
    ChangeRequestList {
        itinerary_id: itinerary_id.trim().to_owned(),
        total: requests.requests.len() as i64,
        change_requests: requests.requests.into_iter().map(Into::into).collect(),
        execution_time_ms: milliseconds(requests.took),
    }
}

impl From<change_requests::ChangeRequest> for ChangeRequest {
    fn from(request: change_requests::ChangeRequest) -> Self {
        let guest = ChangeRequestGuest {
            first_name: request.guest_first_name,
            last_name: request.guest_last_name,
        };
        Self {
            change_request_id: request.change_request_id,
            itinerary_id: request.itinerary_id,
            r#type: request.kind,
            status: request.status,
            channel: request.channel,
            room_index: request.room_index,
            guest: Some(guest).filter(|guest| !guest.first_name.is_empty() || !guest.last_name.is_empty()),
            special_request: request.special_request,
            message: request.message,
            resolution_note: request.resolution_note,
            created_at: rfc3339(request.created_at),
            updated_at: rfc3339(request.updated_at),
            resolved_at: request.resolved_at.map(rfc3339).unwrap_or_default(),
        }
    }
}
