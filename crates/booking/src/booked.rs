//! A booking after it was made: its client reads it, corrects the lead guest, and reads what the
//! property has to say about the stay.
//!
//! A booking of another client is answered like one that does not exist. A different answer would tell
//! anybody who tries out numbers which itineraries there are.

use std::time::{Duration, Instant};

use abeds_db::booking_changes::{self, Links};
use abeds_db::bookings::{self, Booking};
use abeds_db::suppliers::{self, Capability};
use abeds_foundation::error::{ApiError, Code};
use jiff::Timestamp;
use laravel::db;
use serde::Deserialize;

use crate::failure::failed;
use crate::guests::{Guest, test_name};
use crate::stay::invalid;
use crate::{BookingService, Buyer};

/// A booking as its client reads it.
#[derive(Clone, Debug, Default)]
pub struct Itinerary {
    pub booking: Booking,
    pub links: Links,
    /// The guest of a test booking as it was sent, for what a [`Booking`] does not keep of it.
    pub test_guest: Option<Guest>,
}

/// What a client corrects. A field that is missing or blank stays as it is, so nothing can be emptied.
/// The names are those of the JSON body.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct UpdateRequest {
    pub guest: Option<GuestChange>,
    pub special_instructions: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct GuestChange {
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Updated {
    pub itinerary: Itinerary,
    /// Nothing was written.
    pub is_test: bool,
    pub message: String,
    pub took: Duration,
}

/// Something the property tells about a stay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub id: String,
    pub kind: &'static str,
    pub title: &'static str,
    pub content: String,
}

#[derive(Clone, Debug)]
pub struct Notices {
    pub notices: Vec<Notice>,
    pub issued_at: Timestamp,
    pub took: Duration,
}

impl BookingService {
    pub async fn get(&self, buyer: &Buyer, itinerary_id: &str) -> Result<Itinerary, ApiError> {
        if buyer.tests(itinerary_id) {
            return self.test_booking(buyer, itinerary_id);
        }
        let booking = self.find(buyer, itinerary_id).await?;
        let links = booking_changes::links_of(itinerary_id, buyer.client_id.as_deref()).await;
        let links = links.unwrap_or_else(|error| {
            tracing::warn!(%error, itinerary_id, "a booking is answered without what it replaces");
            Links::default()
        });
        Ok(Itinerary {
            booking,
            links,
            test_guest: None,
        })
    }

    pub(crate) async fn find(&self, buyer: &Buyer, itinerary_id: &str) -> Result<Booking, ApiError> {
        let booking = bookings::find(itinerary_id, buyer.client_id.as_deref()).await;
        let booking = booking.map_err(|error| failed("booking lookup failed", &error))?;
        booking.ok_or_else(|| not_found(itinerary_id))
    }

    /// Changes our own record. The supplier is not told.
    pub async fn update(&self, buyer: &Buyer, itinerary_id: &str, request: UpdateRequest) -> Result<Updated, ApiError> {
        let started = Instant::now();
        let mut itinerary = self.get(buyer, itinerary_id).await?;
        check_open(&itinerary.booking)?;
        if request.guest.is_some() {
            self.require(buyer, &itinerary.booking, Capability::GuestEditing)
                .await?;
        }
        request.check()?;

        if buyer.is_test {
            request.apply(buyer, &mut itinerary.booking);
            itinerary.booking.updated_at = (self.clock)();
        } else {
            itinerary.booking = self.write(buyer, itinerary_id, &request).await?;
        }
        Ok(Updated {
            itinerary,
            is_test: buyer.is_test,
            message: match buyer.is_test {
                true => "Sandbox update simulated successfully; nothing was written.".to_owned(),
                false => format!("Itinerary {itinerary_id} updated."),
            },
            took: started.elapsed(),
        })
    }

    /// The row is read again under a lock: a booking that was cancelled in the meantime stays as it was,
    /// and two changes at a time do not undo each other.
    async fn write(&self, buyer: &Buyer, itinerary_id: &str, request: &UpdateRequest) -> Result<Booking, ApiError> {
        let written = db::transaction(async |tx| {
            let Some(before) = bookings::lock(tx, itinerary_id, buyer.client_id.as_deref()).await? else {
                return Ok(Err(not_found(itinerary_id)));
            };
            if let Err(refusal) = check_open(&before) {
                return Ok(Err(refusal));
            }
            let mut booking = before.clone();
            request.apply(buyer, &mut booking);
            let is_changed = booking != before;
            if let Some(at) = bookings::write_guest(tx, &booking).await? {
                booking.updated_at = at;
            }
            if is_changed {
                self.tell(tx, "booking.updated", &booking).await?;
            }
            Ok(Ok(booking))
        });
        written
            .await
            .unwrap_or_else(|error| Err(failed("booking update failed", &error)))
    }

    pub async fn notices(&self, buyer: &Buyer, itinerary_id: &str) -> Result<Notices, ApiError> {
        let started = Instant::now();
        let Itinerary { booking, .. } = self.get(buyer, itinerary_id).await?;
        self.require(buyer, &booking, Capability::PropertyNotifications).await?;
        Ok(Notices {
            notices: notices(&booking),
            issued_at: (self.clock)(),
            took: started.elapsed(),
        })
    }

    /// Refuses what the supplier of the booking cannot do. The booking has to be read before: for that
    /// of another client the answer is that there is none, not what its supplier can do.
    pub(crate) async fn require(
        &self,
        buyer: &Buyer,
        booking: &Booking,
        capability: Capability,
    ) -> Result<(), ApiError> {
        // A made-up booking has no supplier, and test mode shows everything there is.
        if buyer.tests(&booking.itinerary_id) {
            return Ok(());
        }
        let is_capable = suppliers::is_capable(&booking.supplier_code, capability).await;
        if is_capable.map_err(|error| failed("supplier capability lookup failed", &error))? {
            return Ok(());
        }
        let key = capability.as_str();
        let supplier = match booking.supplier_code.trim() {
            "" => "unknown".to_owned(),
            code => code.to_lowercase(),
        };
        let message = format!("{key} is not supported by supplier {supplier:?}");
        Err(ApiError::new(Code::NotSupported, message).with_field(key))
    }
}

impl UpdateRequest {
    fn check(&self) -> Result<(), ApiError> {
        let email = self.guest.as_ref().and_then(|guest| stated(&guest.email));
        if email.is_some_and(|email| !email.contains('@')) {
            return Err(invalid("guest.email", "guest.email must be a valid address"));
        }
        Ok(())
    }

    /// Who books as "Test Test" stays it, whatever is sent. An operator can also open the booking of a
    /// client: that one has a real guest, whose name is not touched.
    fn apply(&self, buyer: &Buyer, booking: &mut Booking) {
        let sent = GuestChange::default();
        let sent = self.guest.as_ref().unwrap_or(&sent);
        let set = |field: &mut String, sent: &Option<String>| {
            if let Some(text) = stated(sent) {
                text.clone_into(field);
            }
        };
        if !buyer.books_test_guests() {
            set(&mut booking.guest_first_name, &sent.first_name);
            set(&mut booking.guest_last_name, &sent.last_name);
        } else if buyer.is_test || booking.client_id.is_none() {
            (booking.guest_first_name, booking.guest_last_name) = test_name();
        }
        set(&mut booking.guest_email, &sent.email);
        set(&mut booking.guest_phone, &sent.phone);
        set(&mut booking.special_instructions, &self.special_instructions);
    }
}

fn stated(text: &Option<String>) -> Option<&str> {
    text.as_deref().filter(|text| !text.trim().is_empty())
}

/// A cancelled booking is a closed record.
fn check_open(booking: &Booking) -> Result<(), ApiError> {
    check_made(booking)?;
    if booking.is_cancelled() {
        let message = format!(
            "itinerary {} is cancelled and can no longer be modified",
            booking.itinerary_id
        );
        return Err(ApiError::new(Code::RuleViolation, message).with_field("itinerary_id"));
    }
    Ok(())
}

/// An attempt is no booking yet. Only an operator can come across one.
pub(crate) fn check_made(booking: &Booking) -> Result<(), ApiError> {
    let status = booking.status.to_uppercase();
    if status != "BOOKING" && status != "FAILED" {
        return Ok(());
    }
    let itinerary_id = &booking.itinerary_id;
    Err(ApiError::conflict(format!(
        "itinerary {itinerary_id} is a {status} booking attempt, not a booking: it cannot be changed or cancelled"
    )))
}

pub(crate) fn not_found(itinerary_id: &str) -> ApiError {
    ApiError::not_found(format!("itinerary {itinerary_id} was not found"))
}

/// The same few sentences for every stay. Only the confirmation number comes from the property.
fn notices(booking: &Booking) -> Vec<Notice> {
    let itinerary_id = &booking.itinerary_id;
    let guest = format!("{} {}", booking.guest_first_name, booking.guest_last_name);
    let notice = |id: &str, kind, title, content| Notice {
        id: format!("notif_{id}_{itinerary_id}"),
        kind,
        title,
        content,
    };
    let checkin = format!(
        "Check-in opens at 15:00 on {}. Present itinerary {itinerary_id} and a government-issued photo ID at reception.",
        booking.checkin
    );
    let parking = format!(
        "Parking is reserved for {}. Contact the front desk to arrange an airport transfer.",
        guest.trim()
    );
    let mut notices = vec![
        notice("checkin", "CHECKIN_INSTRUCTION", "Check-in details", checkin),
        notice("parking", "PARKING_INFO", "Parking and transfers", parking),
    ];
    let number = &booking.hotel_confirmation_number;
    if !number.is_empty() {
        let content = format!("The property confirmed this stay under reference {number}.");
        notices.push(notice("hcn", "KEY_CODE", "Property confirmation number", content));
    }
    notices
}
