//! What a Case says about a booking that the supplier has, or can have, and that the client does not want.

use abeds_db::incidents::{Incident, Untold};

use super::{or_dash, price, stay, with_id};

/// Another word for a booking that was replaced: the same one can have failed before.
pub(super) fn reference(incident: &Untold) -> String {
    let booking_id = &incident.booking_id;
    match incident.incident() {
        Incident::ReplacedNotCancelled => format!("[ABEDS change {booking_id}]"),
        Incident::ExistsAtSupplier | Incident::OutcomeUnknown => format!("[ABEDS failed booking {booking_id}]"),
    }
}

pub(super) fn title(incident: &Untold) -> String {
    let supplier = supplier(incident);
    let mut title = match incident.incident() {
        Incident::ExistsAtSupplier => {
            format!("Failed booking exists at supplier - cancel or dispute at {supplier}")
        }
        Incident::OutcomeUnknown => {
            format!("Failed booking may exist at supplier - cancel or dispute at {supplier}")
        }
        Incident::ReplacedNotCancelled => {
            format!("Amended booking not cancelled - guest holds two bookings at {supplier}")
        }
    };
    if !incident.supplier_ref_id.is_empty() {
        title.push_str(&format!(" ({})", incident.supplier_ref_id));
    }
    title
}

pub(super) fn description(incident: &Untold, lookup_key: &str) -> String {
    let what_to_do = match incident.incident() {
        Incident::ReplacedNotCancelled => {
            return replaced(incident, lookup_key);
        }
        Incident::ExistsAtSupplier => "The supplier HOLDS this booking",
        Incident::OutcomeUnknown => {
            "Whether the supplier holds this booking could not be determined automatically; look it up at the supplier \
             by the references below"
        }
    };
    let status = match &*incident.supplier_status {
        "" => String::new(),
        status => format!(" (supplier status: {status})"),
    };
    let hold_id = incident.hold_id.map(|id| id.to_string()).unwrap_or_default();
    format!(
        "ACTION: cancel or dispute this booking at the supplier.\n\nOur client was told this booking FAILED, so ArabiaBeds \
         will not keep it, confirm it or charge it to the client. {what_to_do}{status}. It was not cancelled \
         automatically. Cancel it at the supplier (or dispute any charge), then close this Case.\n\nSupplier: \
         {}\nSupplier booking reference: {}\nOur reference at the supplier: {}\nCreate idempotency key: {}\nArabiaBeds \
         booking id: {}\nArabiaBeds itinerary id: {} (status FAILED)\nHold (prebook) id: {}\n{}\nFailure: {}",
        with_code(incident),
        or_dash(&incident.supplier_ref_id),
        or_dash(lookup_key),
        or_dash(&incident.idempotency_key),
        incident.booking_id,
        incident.itinerary_id,
        or_dash(&hold_id),
        booking(incident),
        or_dash(&incident.reason),
    )
}

fn replaced(incident: &Untold, lookup_key: &str) -> String {
    format!(
        "ACTION: cancel the ORIGINAL booking below at the supplier, or settle it with the client.\n\nOur client amended \
         this booking through the API. The replacement booking was made and confirmed, but the original booking below was \
         NOT cancelled automatically, so the guest currently holds two bookings. Both stay visible to the client. Do not \
         cancel the replacement.\n\nWhat happened: {}\n\nSupplier: {}\nSupplier booking reference (original): {}\nOur \
         reference at the supplier: {}\nArabiaBeds booking id (original): {}\nArabiaBeds itinerary id (original): {}\n{}",
        or_dash(&incident.reason),
        with_code(incident),
        or_dash(&incident.supplier_ref_id),
        or_dash(lookup_key),
        incident.booking_id,
        incident.itinerary_id,
        booking(incident),
    )
}

fn supplier(incident: &Untold) -> &str {
    match &*incident.supplier_name {
        "" => "the supplier",
        name => name,
    }
}

fn with_code(incident: &Untold) -> String {
    format!("{} ({})", supplier(incident), or_dash(&incident.supplier_code))
}

fn booking(incident: &Untold) -> String {
    let amount = if incident.total_amount > 0.0 {
        let amount = price(incident.total_amount, &incident.currency);
        format!("{amount} (what the client was quoted)")
    } else {
        "-".to_owned()
    };
    format!(
        "Client: {}\nLead guest: {}\nHotel: {}\nStay: {}\nAmount: {amount}",
        or_dash(&incident.client_id),
        or_dash(&incident.guest_name),
        with_id(&incident.property_name, &incident.property_id),
        stay(incident.checkin, incident.checkout),
    )
}
