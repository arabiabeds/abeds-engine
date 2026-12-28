//! Small wishes for a stay that is booked: another guest name, another special request, or anything else
//! in words. Nothing is priced or booked again.
//!
//! ```text
//! request -> online   a supplier that can does it at once         -> finalized, and our booking says so
//!         -> e-mail   everybody else is written to (`email`)      -> in progress, until an operator has
//!                                                                    read the answer and settles it
//! ```
//!
//! The client is told about every step, in the answer or by an event. Correcting our own record without
//! asking the supplier is something else, see [`update`](BookingService::update).

mod email;

use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use abeds_db::bookings::{self, Booking};
use abeds_db::cancellations;
use abeds_db::change_requests::{self, ChangeRequest, Channel, Contact, Settlement};
use abeds_foundation::error::{ApiError, Code};
use abeds_sessionlog::Kind;
use abeds_supplier::{ErrorKind, RoomDetailsChange};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use laravel::db;
use regex::Regex;
use serde::Deserialize;
use serde_json::json;
use serde_json::value::RawValue;

use crate::change::is_standing;
use crate::failure::failed;
use crate::quote::random_hex;
use crate::refund::{CANCELLED, is_cancelled};
use crate::stay::invalid;
use crate::{BookingService, Buyer, to_the_end};

const GUEST_NAME: &str = "guest_name";
const SPECIAL_REQUEST: &str = "special_request";
const OTHER: &str = "other";
pub(crate) const IN_PROGRESS: &str = "in_progress";
pub(crate) const FINALIZED: &str = "finalized";
pub(crate) const REJECTED: &str = "rejected";

/// Who settles a request that the supplier did online.
const SUPPLIER: &str = "supplier_api";

/// The most characters of a name and of a text.
const MAX_NAME: usize = 100;
const MAX_TEXT: usize = 2000;

/// The names are those of the JSON body.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct NewChangeRequest {
    /// `guest_name`, `special_request` or `other`. Each takes only its own fields.
    pub r#type: String,
    pub guest: Option<WantedGuest>,
    /// Counted from 0. Without one the wish is about the booking as a whole.
    pub room_index: Option<i64>,
    pub special_request: Option<String>,
    /// For the supplier to read, with any type.
    pub message: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct WantedGuest {
    pub first_name: String,
    pub last_name: String,
}

#[derive(Clone, Debug)]
pub struct ChangeRequested {
    pub request: ChangeRequest,
    /// Nothing was stored, and nobody was asked.
    pub is_test: bool,
    pub message: String,
    pub took: Duration,
}

#[derive(Clone, Debug)]
pub struct ChangeRequests {
    pub requests: Vec<ChangeRequest>,
    pub took: Duration,
}

/// Why a supplier did not do online what was asked.
enum NotOnline {
    /// It cannot, so it was not asked.
    Unsupported,
    /// For our operations.
    Failed(String),
}

impl BookingService {
    pub async fn request_change(
        self: &Arc<Self>,
        buyer: &Buyer,
        itinerary_id: &str,
        request: &NewChangeRequest,
    ) -> Result<ChangeRequested, ApiError> {
        let started = Instant::now();
        let request = request.checked()?;
        let booking = self.get(buyer, itinerary_id.trim()).await?.booking;
        let now = (self.clock)();
        check_open(&booking, &request, now)?;
        if request.kind == GUEST_NAME && buyer.client_id.is_none() {
            let message = "a portal booking carries the guest name Test Test (§3.5); its guest name cannot be changed";
            return Err(ApiError::new(Code::RuleViolation, message).with_field("type"));
        }
        let prefix = if buyer.is_test { "TEST-CRQ-" } else { "ABD-CRQ-" };
        let request = ChangeRequest {
            change_request_id: format!("{prefix}{}", random_hex::<6>().to_uppercase()),
            client_id: buyer.client_id.clone().unwrap_or_default(),
            itinerary_id: booking.itinerary_id.clone(),
            booking_id: booking.booking_id.clone(),
            status: IN_PROGRESS.to_owned(),
            channel: Channel::Email.as_str().to_owned(),
            created_at: now,
            updated_at: now,
            ..request
        };
        if buyer.is_test {
            let message = "Sandbox change request simulated; nothing was stored, sent to a supplier or e-mailed.";
            return Ok(ChangeRequested {
                request,
                is_test: true,
                message: message.to_owned(),
                took: started.elapsed(),
            });
        }
        let (service, buyer) = (Arc::clone(self), buyer.clone());
        to_the_end(async move {
            let (request, message) = service.ask(&buyer, booking, request).await?;
            Ok(ChangeRequested {
                request,
                is_test: false,
                message,
                took: started.elapsed(),
            })
        })
        .await
    }

    pub async fn change_requests(&self, buyer: &Buyer, itinerary_id: &str) -> Result<ChangeRequests, ApiError> {
        let started = Instant::now();
        let itinerary_id = itinerary_id.trim();
        self.get(buyer, itinerary_id).await?;
        let requests = if buyer.tests(itinerary_id) {
            Vec::new()
        } else {
            let requests = change_requests::of_booking(itinerary_id, buyer.client_id.as_deref()).await;
            requests.map_err(|error| failed("change request list failed", &error))?
        };
        Ok(ChangeRequests {
            requests,
            took: started.elapsed(),
        })
    }

    /// A request in the words of the partner API, for the agency that is linked to the client.
    #[must_use]
    pub fn as_partners_read(&self, request: &ChangeRequest) -> Box<RawValue> {
        (self.partner_view.change_request)(request)
    }

    pub async fn change_request(
        &self,
        buyer: &Buyer,
        itinerary_id: &str,
        change_request_id: &str,
    ) -> Result<ChangeRequest, ApiError> {
        let (itinerary_id, id) = (itinerary_id.trim(), change_request_id.trim());
        self.get(buyer, itinerary_id).await?;
        let request = if buyer.tests(itinerary_id) {
            None
        } else {
            let request = change_requests::find(id, itinerary_id, buyer.client_id.as_deref()).await;
            request.map_err(|error| failed("change request lookup failed", &error))?
        };
        request.ok_or_else(|| ApiError::not_found(format!("change request {id} was not found")))
    }

    /// Asks the supplier, online when it can be asked so. Returns the request as it is afterwards, and what
    /// the client reads about it.
    async fn ask(
        self: &Arc<Self>,
        buyer: &Buyer,
        booking: Booking,
        mut request: ChangeRequest,
    ) -> Result<(ChangeRequest, String), ApiError> {
        let contact = contact_of(&booking).await;
        let is_online = contact.is_online && request.kind != OTHER;
        if is_online {
            Channel::Online.as_str().clone_into(&mut request.channel);
        }
        let session_id = match &buyer.recorder {
            Some(recorder) => Some(recorder.id().await.to_string()),
            None => None,
        };
        let written = db::transaction(async |tx| {
            let written = change_requests::create(tx, &request, &contact.supplier_code, session_id.as_deref()).await?;
            // Of the online way the client only hears how it ended.
            if !is_online {
                self.tell_request(tx, &written).await?;
            }
            Ok::<_, laravel::Error>(written)
        });
        let mut request = written
            .await
            .map_err(|error| failed("change request could not be recorded", &error))?;
        let id = request.change_request_id.clone();
        if let Some(recorder) = &buyer.recorder {
            recorder.set_kind(Kind::Update).await;
            let summary = [("change_request_id", &id), ("type", &request.kind)];
            let summary = summary.map(|(name, value)| (name.to_owned(), json!(value)));
            recorder.summarize(summary.into_iter().collect()).await;
        }

        if is_online {
            match self.change_online(buyer, &request).await {
                Ok(()) => return Ok(self.finalized(buyer, request).await),
                Err(problem) => self.fall_back_to_email(&mut request, problem).await,
            }
        }
        // The client does not wait for the mail server.
        let service = Arc::clone(self);
        let written_to = request.clone();
        drop(abeds_db::to_the_end(async move {
            service.write_to_supplier(&written_to, &booking, &contact).await;
        }));
        note(buyer, "change_request_emailed", &[("change_request_id", &id)]).await;
        let message = format!(
            "The change was sent to the supplier; the request stays in_progress until the supplier answers. Its outcome \
             is pushed as booking.change_request.updated and readable at GET .../change-requests/{id}."
        );
        Ok((request, message))
    }

    /// Only a booking with one line can be changed online: with several nobody knows at which supplier a
    /// room index is.
    async fn change_online(&self, buyer: &Buyer, request: &ChangeRequest) -> Result<(), NotOnline> {
        let lines = cancellations::active_lines(&request.itinerary_id, buyer.client_id.as_deref()).await;
        let mut lines = lines.map_err(|error| NotOnline::Failed(error.to_string()))?;
        if lines.is_empty() {
            return Err(NotOnline::Failed("no supplier has this booking".to_owned()));
        }
        lines.retain(|line| line.status != CANCELLED);
        let [line] = &lines[..] else {
            return Err(NotOnline::Unsupported);
        };
        let setup = self.search.setup();
        let supplier = setup
            .connections
            .for_booking(line.organization_id, &line.supplier_code, line.account_id);
        let changer = supplier.filter(|_| !line.reference_id.is_empty());
        let changer = changer.and_then(|supplier| supplier.room_details());
        let changer = changer.ok_or(NotOnline::Unsupported)?;
        let change = RoomDetailsChange {
            room_index: request.room_index.unwrap_or_default() as usize,
            given_name: request.guest_first_name.clone(),
            family_name: request.guest_last_name.clone(),
            special_request: (request.kind == SPECIAL_REQUEST).then(|| request.special_request.clone()),
        };
        let changed = changer.change_room_details(&self.reference(line), &change).await;
        changed.map_err(|error| match error.kind() {
            ErrorKind::NotSupported => NotOnline::Unsupported,
            _ => NotOnline::Failed(error.to_string()),
        })
    }

    /// The supplier has done it, so our booking says the same from now on.
    async fn finalized(&self, buyer: &Buyer, request: ChangeRequest) -> (ChangeRequest, String) {
        let id = &request.change_request_id;
        let settled = db::transaction(async |tx| {
            let settlement = Settlement {
                status: FINALIZED,
                note: "",
                by: SUPPLIER,
                channel: Some(Channel::Online),
            };
            let settled = change_requests::settle(tx, id, &settlement).await?;
            let settled = settled.ok_or_else(|| laravel::Error::msg("the change request was settled meanwhile"))?;
            if is_kept(&settled) {
                self.apply(tx, &settled).await?;
            }
            self.tell_request(tx, &settled).await?;
            Ok::<_, laravel::Error>(settled)
        });
        match settled.await {
            Ok(settled) => {
                let about = [("change_request_id", id.as_str()), ("channel", SUPPLIER)];
                note(buyer, "change_request_finalized", &about).await;
                let message = "The supplier applied the change; the booking is updated.";
                (settled, message.to_owned())
            }
            Err(error) => {
                tracing::error!(%error, id, "a supplier made a change that is not stored; an operator has to settle it");
                self.tell_alone(&request).await;
                let message =
                    "The supplier applied the change; ArabiaBeds operations will confirm it on the booking shortly.";
                (request, message.to_owned())
            }
        }
    }

    pub(crate) async fn apply(&self, tx: &mut db::Transaction<'_>, request: &ChangeRequest) -> laravel::Result<()> {
        let before = bookings::lock(tx, &request.itinerary_id, None).await?;
        let before = before.ok_or_else(|| laravel::Error::msg("the booking of a change request is gone"))?;
        let mut booking = before.clone();
        if request.kind == GUEST_NAME {
            booking.guest_first_name.clone_from(&request.guest_first_name);
            booking.guest_last_name.clone_from(&request.guest_last_name);
        } else {
            booking.special_instructions.clone_from(&request.special_request);
        }
        let is_changed = booking != before;
        if let Some(at) = change_requests::apply(tx, request).await? {
            booking.updated_at = at;
        }
        if is_changed {
            self.tell(tx, "booking.updated", &booking).await?;
        }
        Ok(())
    }

    /// An unknown outcome is asked about by e-mail like a refusal: either way the supplier says how it is.
    async fn fall_back_to_email(&self, request: &mut ChangeRequest, problem: NotOnline) {
        let id = &request.change_request_id;
        let problem = match problem {
            NotOnline::Unsupported => String::new(),
            NotOnline::Failed(problem) => {
                tracing::warn!(id, problem, "a supplier did not make a change online; it is written to");
                problem
            }
        };
        let recorded = db::transaction(async |tx| change_requests::send_by_email(tx, id, &problem).await);
        if let Err(error) = recorded.await {
            tracing::error!(%error, id, "it is not stored that a supplier is asked by e-mail");
        }
        Channel::Email.as_str().clone_into(&mut request.channel);
        self.tell_alone(request).await;
    }

    /// Outside the transaction of the change, where a missing event must not undo anything.
    async fn tell_alone(&self, request: &ChangeRequest) {
        let told = db::transaction(async |tx| self.tell_request(tx, request).await);
        if let Err(error) = told.await {
            tracing::error!(%error, id = request.change_request_id, "a client is not told about its change request");
        }
    }
}

impl NewChangeRequest {
    /// The request as far as it can be checked without its booking.
    fn checked(&self) -> Result<ChangeRequest, ApiError> {
        let message = self.message.as_deref().unwrap_or_default().trim();
        check_text("message", message)?;
        if self.room_index.is_some_and(|index| index < 0) {
            return Err(invalid("room_index", "room_index must be 0 or more"));
        }
        let kind = self.r#type.trim();
        let mut request = ChangeRequest {
            kind: kind.to_owned(),
            room_index: self.room_index,
            message: message.to_owned(),
            ..Default::default()
        };
        match kind {
            GUEST_NAME => {
                let guest = self.guest.as_ref().ok_or_else(|| {
                    let message = "guest (first_name and last_name) is required for a guest_name change";
                    invalid("guest", message)
                })?;
                let names = [
                    ("guest.first_name", guest.first_name.trim()),
                    ("guest.last_name", guest.last_name.trim()),
                ];
                if let Some((field, _)) = names.iter().find(|(_, name)| name.is_empty()) {
                    return Err(invalid(field, format!("{field} is required")));
                }
                for (field, name) in names {
                    check_name(field, name)?;
                }
                [request.guest_first_name, request.guest_last_name] = names.map(|(_, name)| name.to_owned());
            }
            SPECIAL_REQUEST => {
                let wanted = self.special_request.as_deref().unwrap_or_default().trim();
                if wanted.is_empty() {
                    let message = "special_request is required for a special_request change";
                    return Err(invalid("special_request", message));
                }
                check_text("special_request", wanted)?;
                wanted.clone_into(&mut request.special_request);
            }
            OTHER if message.is_empty() => {
                let message = "message is required for an other change: describe the change";
                return Err(invalid("message", message));
            }
            OTHER => {}
            "" => {
                return Err(invalid(
                    "type",
                    "type is required: guest_name, special_request or other",
                ));
            }
            _ => return Err(invalid("type", "type must be guest_name, special_request or other")),
        }
        if kind != GUEST_NAME && self.guest.is_some() {
            return Err(invalid("guest", "guest belongs to a guest_name change"));
        }
        if kind != SPECIAL_REQUEST && self.special_request.is_some() {
            let message = "special_request belongs to a special_request change";
            return Err(invalid("special_request", message));
        }
        Ok(request)
    }
}

fn check_name(field: &str, name: &str) -> Result<(), ApiError> {
    static NOT_IN_A_NAME: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[\p{Cc}\p{Nd}]").expect("the pattern is fixed"));
    if name.chars().count() > MAX_NAME {
        return Err(invalid(field, format!("{field} is limited to {MAX_NAME} characters")));
    }
    if NOT_IN_A_NAME.is_match(name) {
        let message = format!("{field} must be a name: no digits or control characters");
        return Err(invalid(field, message));
    }
    Ok(())
}

pub(crate) fn check_text(field: &str, text: &str) -> Result<(), ApiError> {
    if text.chars().count() > MAX_TEXT {
        return Err(invalid(field, format!("{field} is limited to {MAX_TEXT} characters")));
    }
    if text
        .chars()
        .any(|char| char.is_control() && !['\n', '\r', '\t'].contains(&char))
    {
        return Err(invalid(field, format!("{field} must not contain control characters")));
    }
    Ok(())
}

/// A wish makes sense while the stay is not over, and for a room that is still booked.
fn check_open(booking: &Booking, request: &ChangeRequest, now: Timestamp) -> Result<(), ApiError> {
    let Booking {
        itinerary_id,
        status,
        checkout,
        ..
    } = booking;
    if booking.is_cancelled() {
        let message = format!("itinerary {itinerary_id} is cancelled; a change cannot be requested");
        return Err(ApiError::conflict(message));
    }
    if !is_standing(booking) {
        let message =
            format!("itinerary {itinerary_id} is {status}; only a CONFIRMED or PENDING booking can be changed");
        return Err(ApiError::conflict(message));
    }
    if TimeZone::UTC.to_datetime(now).date() > *checkout {
        let message = format!(
            "the stay of itinerary {itinerary_id} has ended (checkout {checkout}); a change cannot be requested"
        );
        return Err(ApiError::new(Code::RuleViolation, message).with_field("itinerary_id"));
    }
    let Some(index) = request.room_index else {
        return Ok(());
    };
    let count = booking.room_count.max(booking.rooms.len() as i64).max(1);
    if index >= count {
        let message = format!("room_index must be below the booking's {count} room(s)");
        return Err(invalid("room_index", message));
    }
    let room = booking.rooms.iter().find(|room| room.room_index == index);
    if room.is_some_and(is_cancelled) {
        let message = format!(
            "room {} of itinerary {itinerary_id} is cancelled; a change cannot be requested for it",
            index + 1
        );
        return Err(ApiError::conflict(message)
            .with_detail("reason", &"room_cancelled")
            .with_detail("room_index", &index));
    }
    Ok(())
}

/// Whether a booking has a place for what was changed. It keeps the lead guest, who is in the first room,
/// and one special request.
pub(crate) fn is_kept(request: &ChangeRequest) -> bool {
    request.kind != OTHER && request.room_index.is_none_or(|index| index == 0)
}

/// A client is not refused because we do not find our own notes. The e-mail then goes to our operations
/// alone, with what the booking says.
pub(crate) async fn contact_of(booking: &Booking) -> Contact {
    let itinerary_id = &booking.itinerary_id;
    match change_requests::contact_of(itinerary_id).await {
        Ok(Some(contact)) => return contact,
        Ok(None) => tracing::error!(itinerary_id, "a booking to be changed is gone"),
        Err(error) => tracing::error!(%error, itinerary_id, "it cannot be read how a supplier is asked for a change"),
    }
    Contact {
        property_name: booking.property_name.clone(),
        hotel_confirmation_number: booking.hotel_confirmation_number.clone(),
        is_online: true,
        ..Default::default()
    }
}

async fn note(buyer: &Buyer, name: &str, about: &[(&str, &str)]) {
    if let Some(recorder) = &buyer.recorder {
        let about = about.iter().map(|(name, value)| ((*name).to_owned(), json!(value)));
        recorder.note(name, about.collect()).await;
    }
}

#[cfg(test)]
mod tests {
    use abeds_db::booking_room::BookingRoom;

    use super::*;

    #[test]
    fn a_name_has_no_digits_of_any_script() {
        for name in ["Ayşe", "O'Neil-Kaya", "J. R.", "محمد"] {
            assert!(check_name("guest.first_name", name).is_ok(), "{name}");
        }
        for name in ["R2", "محمد٢", "Jane\u{7}", "Jane\nDoe"] {
            assert!(check_name("guest.first_name", name).is_err(), "{name:?}");
        }
    }

    #[test]
    fn a_wish_can_come_until_the_day_of_the_checkout_is_over() {
        let booking = Booking {
            status: "CONFIRMED".to_owned(),
            checkout: "2027-06-03".parse().unwrap(),
            ..Default::default()
        };
        let is_open = |now: &str| check_open(&booking, &ChangeRequest::default(), now.parse().unwrap()).is_ok();

        assert!(is_open("2027-06-03T23:59:59Z"));
        assert!(!is_open("2027-06-04T00:00:00Z"));
    }

    /// Older bookings have rooms without a count, or a count without rooms.
    #[test]
    fn a_wish_is_for_a_room_the_booking_has() {
        let has_room = |room_count, rooms: usize, room_index| {
            let booking = Booking {
                status: "CONFIRMED".to_owned(),
                checkout: "2027-06-03".parse().unwrap(),
                room_count,
                rooms: vec![BookingRoom::default(); rooms],
                ..Default::default()
            };
            let request = ChangeRequest {
                room_index: Some(room_index),
                ..Default::default()
            };
            check_open(&booking, &request, "2027-06-01T00:00:00Z".parse().unwrap()).is_ok()
        };

        assert!(has_room(0, 0, 0));
        assert!(!has_room(0, 0, 1));
        assert!(has_room(0, 2, 1));
        assert!(has_room(3, 0, 2));
        assert!(!has_room(3, 2, 3));
    }
}
