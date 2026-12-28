//! What our operations are told of a supplier that charges more than it had confirmed: by e-mail at once, and in
//! Salesforce.

use abeds_db::change_requests::Delivery;
use abeds_db::creates::Dispute;
use abeds_db::price_disputes::Untold;
use laravel::mail::Message;
use laravel::queue::{Queueable, job};
use laravel::{Error, Result};
use serde_json::{Value, json};

use super::{or_dash, price, stay, with_id};
use crate::post;

pub(super) fn reference(dispute: &Untold) -> String {
    format!("[ABEDS price dispute {}]", dispute.id)
}

pub(super) fn title(dispute: &Untold) -> String {
    let mut title = format!(
        "Supplier price rose at book - dispute {} with {}",
        difference(dispute),
        supplier(dispute)
    );
    if !dispute.supplier_ref_id.is_empty() {
        title.push_str(&format!(" ({})", dispute.supplier_ref_id));
    }
    title
}

pub(super) fn description(dispute: &Untold) -> String {
    let currency = &dispute.currency;
    let client_price = if dispute.client_total > 0.0 {
        let total = price(dispute.client_total, &dispute.client_currency);
        format!("{total} (unchanged; the client is not charged the difference)")
    } else {
        "-".to_owned()
    };
    format!(
        "ACTION: dispute the price difference with the supplier. A Dispute__c is attached to this Case once the booking is \
         in Salesforce.\n\nThe supplier charged more at book than it asked at prebook. The booking was confirmed at the \
         client's price and was not held up.\n\nPrebook price (supplier): {}\nBook price (supplier): {}\nDifference to \
         dispute: {}\nClient price: {client_price}\n\nSupplier: {} ({})\nSupplier booking reference: {}\nArabiaBeds \
         itinerary id: {}\nArabiaBeds booking id: {}\nArabiaBeds price dispute id: {}\nLead guest: {}\nHotel: {}\nStay: {}",
        price(dispute.expected_amount, currency),
        price(dispute.booked_amount, currency),
        difference(dispute),
        supplier(dispute),
        or_dash(&dispute.supplier_code),
        or_dash(&dispute.supplier_ref_id),
        dispute.itinerary_id,
        dispute.booking_id,
        dispute.id,
        or_dash(&dispute.guest_name),
        with_id(&dispute.property_name, &dispute.property_id),
        stay(dispute.checkin, dispute.checkout),
    )
}

/// The `Dispute__c`: the supplier stands by its price, we by the one it had confirmed, and nobody has given way yet.
pub(super) fn fields(dispute: &Untold, booking: &str, case_id: &str) -> Value {
    let currency = dispute.currency.to_uppercase();
    let explanation = format!(
        "Opened automatically by the ArabiaBeds engine: {} charged {} at book against {} at prebook (difference {}). \
         Itinerary {}, supplier reference {}.",
        supplier(dispute),
        price(dispute.booked_amount, &currency),
        price(dispute.expected_amount, &currency),
        price(dispute.booked_amount - dispute.expected_amount, &currency),
        dispute.itinerary_id,
        dispute.supplier_ref_id,
    );
    json!({
        "Booking__c": booking,
        "Case__c": case_id,
        "Supplier_Disputed_Amount__c": dispute.booked_amount,
        "Supplier_Disputed_Currency__c": currency,
        "Arabiabeds_Accepted_Amount__c": dispute.expected_amount,
        "Arabiabeds_Accepted_Currency__c": currency,
        "Supplier_Accepted__c": false,
        "Arabiabeds_Accepted__c": false,
        "Agency_Accepted__c": false,
        "Explanation__c": explanation,
    })
}

fn supplier(dispute: &Untold) -> &str {
    match &*dispute.supplier_name {
        "" => "the supplier",
        name => name,
    }
}

fn difference(dispute: &Untold) -> String {
    price(dispute.booked_amount - dispute.expected_amount, &dispute.currency)
}

#[derive(Queueable)]
struct PriceDisputeLetter {
    recipients: Vec<String>,
    subject: String,
    text: String,
}

/// Writes to our operations, in the background.
pub(super) fn write(
    recipients: Vec<String>,
    itinerary_id: &str,
    booking_id: &str,
    supplier_code: &str,
    supplier_ref_id: &str,
    dispute: &Dispute,
) {
    let Dispute {
        expected,
        booked,
        currency,
        ..
    } = dispute;
    let difference = booked - expected;
    let letter = PriceDisputeLetter {
        recipients,
        subject: format!(
            "Price dispute: {supplier_code} booking {supplier_ref_id} confirmed {difference:.2} {currency} above the price"
        ),
        text: format!(
            "A supplier confirmed a booking above the price we created it at.\nThe booking stands and the client was \
             charged its quoted price; a price dispute is open.\n\nItinerary:        {itinerary_id}\nBooking:          \
             {booking_id}\nSupplier:         {supplier_code}\nSupplier booking: {supplier_ref_id}\nCreated at:       \
             {expected:.2} {currency}\nConfirmed at:     {booked:.2} {currency}\nDifference:       {difference:.2} \
             {currency}\n\nContest it with the supplier, then settle it at /admin/backoffice?tab=disputes.\n"
        ),
    };
    post::later(async move { letter.dispatch().await.map(drop) });
}

#[job(
    name = "bookings.price-dispute-letter",
    tries = 3,
    backoff = [1.minutes(), 10.minutes()],
    timeout = 3.minutes()
)]
impl PriceDisputeLetter {
    async fn handle(self) -> Result<()> {
        let message = Message::new()
            .subject(self.subject)
            .text(self.text)
            .tag("category", "price-dispute-opened");
        match post::send(&self.recipients, message).await {
            Delivery::Failed(why) => Err(Error::msg(format!("our operations did not get an e-mail: {why}"))),
            Delivery::Sent(_) | Delivery::Skipped(_) => Ok(()),
        }
    }
}
