//! The e-mail that asks a supplier for a change.
//!
//! It names the booking by our number, the supplier's and the hotel's. Who the client is and what anything
//! costs is none of the supplier's business.

use abeds_db::bookings::Booking;
use abeds_db::change_requests::{self, ChangeRequest, Contact, Delivery};
use laravel::db;
use laravel::mail::Message;

use super::{GUEST_NAME, SPECIAL_REQUEST};
use crate::{BookingService, post};

impl BookingService {
    /// Writes to the supplier and to our operations, who read its answer. What became of the e-mail is
    /// stored, because without it nobody works on the request.
    pub(crate) async fn write_to_supplier(&self, request: &ChangeRequest, booking: &Booking, contact: &Contact) {
        let id = &request.change_request_id;
        let operations = self.operations_mail.iter().map(String::as_str);
        let recipients = post::recipients(std::iter::once(&*contact.email).chain(operations));
        let delivery = if recipients.is_empty() {
            let why =
                "no recipient: the supplier profile has no change_request_email and CHANGE_REQUEST_EMAIL is not set";
            Delivery::Failed(why.to_owned())
        } else {
            self.mail(&recipients, message(request, booking, contact)).await
        };
        if !matches!(delivery, Delivery::Sent(_)) {
            tracing::error!(
                id,
                ?delivery,
                "a supplier is not asked for a change; an operator has to do it"
            );
        }
        let recorded =
            db::transaction(async |tx| change_requests::record_email(tx, id, &recipients, &delivery).await).await;
        if let Err(error) = recorded {
            tracing::error!(%error, id, ?delivery, "what became of an e-mail to a supplier is not stored");
        }
    }

    async fn mail(&self, recipients: &[String], mut message: Message) -> Delivery {
        if let Some(address) = self.operations_mail.first() {
            message = message.reply_to(address);
        }
        match post::send(recipients, message).await {
            Delivery::Skipped(_) => {
                Delivery::Skipped("mail is not configured on this deployment (MAILGUN_API_KEY); logged only".to_owned())
            }
            delivery => delivery,
        }
    }
}

fn message(request: &ChangeRequest, booking: &Booking, contact: &Contact) -> Message {
    let ChangeRequest { change_request_id, .. } = request;
    let Contact {
        reservations,
        property_name,
        ..
    } = contact;
    let checkin = booking.checkin.to_string();
    let subject = if reservations.is_empty() {
        format!("Change request {change_request_id}: {property_name}, {checkin}")
    } else {
        format!("Change request {change_request_id}: booking {reservations}, {property_name}, {checkin}")
    };
    let guest = format!("{} {}", booking.guest_first_name, booking.guest_last_name);
    let rooms = booking.room_count.max(1).to_string();
    let checkout = booking.checkout.to_string();
    let facts = [
        ("Our reference", change_request_id.as_str()),
        ("Our booking", &booking.itinerary_id),
        ("Your booking", reservations),
        ("Hotel confirmation", &contact.hotel_confirmation_number),
        ("Hotel", property_name),
        ("Address", &contact.address),
        ("Check-in", &checkin),
        ("Check-out", &checkout),
        ("Room", &booking.room_name),
        ("Rooms", &rooms),
        ("Lead guest", guest.trim()),
    ];
    let facts = facts.map(|(name, value)| {
        let value = if value.is_empty() { "-" } else { value };
        format!("{:<20}{value}\n", format!("{name}:"))
    });
    let text = format!(
        "Dear reservations team,\n\nPlease apply the following change to this reservation.\n\n{}\nRequested change\n\
         ----------------\n{}\n\nPlease reply to this e-mail, quoting {change_request_id}, to confirm the change has \
         been applied -- or to tell us why it cannot be.\n\nThank you,\nArabiaBeds Operations\n",
        facts.concat(),
        wish(request, booking),
    );
    Message::new()
        .subject(subject)
        .text(text)
        .tag("category", "booking-change-request")
}

fn wish(request: &ChangeRequest, booking: &Booking) -> String {
    let room = match request.room_index {
        Some(index) => format!("room {} of {}", index + 1, booking.room_count.max(1)),
        None => "the booking".to_owned(),
    };
    let mut wish = match request.kind.as_str() {
        GUEST_NAME => format!(
            "Change the guest name of {room}\n  from: {} {}\n  to:   {} {}",
            booking.guest_first_name, booking.guest_last_name, request.guest_first_name, request.guest_last_name
        ),
        SPECIAL_REQUEST => format!(
            "Change the special request of {room} to:\n  {}",
            request.special_request
        ),
        _ => format!("Change request for {room}:"),
    };
    if !request.message.is_empty() {
        wish.push_str("\n\n");
        wish.push_str(&request.message);
    }
    wish
}
