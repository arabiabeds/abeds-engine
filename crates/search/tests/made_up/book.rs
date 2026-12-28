//! The booking half of a made-up supplier: what it says to its own quote right before the booking, to the
//! create and to the question what became of it. The Go recorder has the same one: see
//! `parity_made_up_book.go`.

use abeds_supplier::{
    BedChoice, Booking, BookingRequest, CreateFailure, Error, ErrorKind, Price, Quote, QuoteRoom, Reference, Snapshot,
    Status,
};
use jiff::Timestamp;
use serde_json::json;

use super::number;
use super::quote::{ASKED, quote};

fn thousandths(amount: f64, factor: i64) -> f64 {
    ((amount * 10_000.0).round() as i64 * factor / 1000) as f64 / 10_000.0
}

/// The answer to a quote of its own, whose offers had the states `quoted`.
pub fn again(quoted: &str) -> abeds_supplier::Result<Quote> {
    let hash = number(&format!("again|{quoted}"));
    let bits = |at: u32, count: u64| (hash >> at) % count;
    let outcome = bits(3, 40) as usize;
    let failures = [
        ErrorKind::OfferUnavailable,
        ErrorKind::OfferChanged,
        ErrorKind::Pending,
        ErrorKind::Rejected,
        ErrorKind::Ambiguous,
        ErrorKind::Unavailable,
    ];
    if let Some(kind) = failures.get(outcome) {
        return Err(Error::new(*kind, "made up"));
    }
    let states: Vec<String> = quoted.split('&').map(str::to_owned).collect();
    let mut quote = quote(&states)?;
    let mut factor = [1000, 1000, 950, 1020][bits(10, 4) as usize];
    quote.state = format!("again of {quoted}").into_bytes();
    match outcome {
        6 => quote.currency = "GBP".to_owned(),
        7 => quote.refundable = !quote.refundable,
        8 => factor = 1500,
        _ => {}
    }
    quote.total_amount = thousandths(quote.total_amount, factor);
    quote.nightly_amount = thousandths(quote.nightly_amount, factor);
    match bits(14, 4) {
        0 => quote.rooms.clear(),
        1 => {
            for room in &mut quote.rooms {
                *room = QuoteRoom {
                    room_index: room.room_index,
                    room_id: String::new(),
                    room_name: String::new(),
                    rate_id: String::new(),
                    board: None,
                    adults: 0,
                    children_ages: Vec::new(),
                    nightly_amount: room.nightly_amount,
                    total_amount: room.total_amount,
                    refundable: room.refundable,
                    refundability: None,
                    cancellation_policy: "As before".to_owned(),
                    cancel_deadline: String::new(),
                    cancel_penalties: Vec::new(),
                    tax_lines: Vec::new(),
                    remarks: Vec::new(),
                };
            }
        }
        _ => {}
    }
    if bits(17, 3) == 0 {
        quote.cancel_penalties.clear();
    }
    Ok(quote)
}

/// Our own keys are random UUIDs, new each time.
fn masked(key: &str) -> &str {
    match key.as_bytes() {
        bytes if bytes.len() == 36 && bytes[14] == b'4' => "<uuid>",
        _ => key,
    }
}

pub fn create(
    supplier: &str,
    account: i64,
    state: &[u8],
    request: &BookingRequest,
) -> Result<Booking, Box<CreateFailure>> {
    let state = String::from_utf8(state.to_vec()).unwrap();
    let (guest, address) = (&request.guest, &request.guest.address);
    let rooms = request.rooms.iter().map(|room| {
        let guests = room.guests.iter();
        let guests = guests.map(|guest| [&guest.first_name, &guest.last_name, &guest.title, &guest.birth_date]);
        json!({"room": room.room_index, "guests": guests.collect::<Vec<_>>()})
    });
    let guest = [
        &guest.first_name,
        &guest.last_name,
        &guest.email,
        &guest.phone,
        &guest.title,
        &guest.birth_date,
    ];
    let address = [
        &address.line1,
        &address.city,
        &address.state_province,
        &address.postal_code,
        &address.country_code,
    ];
    ASKED.lock().unwrap().push(json!({
        "supplier": supplier,
        "account": account,
        "what": "create",
        "state": state,
        "guest": guest,
        "address": address,
        "rooms": rooms.collect::<Vec<_>>(),
        "special_instructions": request.special_instructions,
        "key": masked(&request.idempotency_key),
    }));

    let hash = number(&format!("create|{state}"));
    let bits = |at: u32, count: u64| (hash >> at) % count;
    let id = format!("B{}", hash % 1_000_000);
    let lookup_key = Some(request.idempotency_key.clone());
    let nothing = Reference::default();
    let found = Reference {
        id: None,
        lookup_key: lookup_key.clone(),
        state: format!("lookup of {id}").into_bytes(),
    };
    let named = Reference {
        id: Some(id.clone()),
        lookup_key: lookup_key.clone(),
        state: format!("booking {id}").into_bytes(),
    };
    let only_key = Reference {
        lookup_key,
        ..Default::default()
    };
    let failed = |kind, reference| {
        Err(Box::new(CreateFailure {
            error: Error::new(kind, "made up <create>"),
            reference,
            status: None,
            supplier_status: String::new(),
        }))
    };
    let mut status = [
        Status::Confirmed,
        Status::Confirmed,
        Status::Pending,
        Status::OnRequest,
        Status::PendingPayment,
    ][bits(9, 5) as usize];
    let mut reference = named.clone();
    match bits(3, 24) {
        0 => return failed(ErrorKind::Rejected, nothing),
        1 => return failed(ErrorKind::Rejected, named),
        2 => return failed(ErrorKind::Ambiguous, found),
        3 => return failed(ErrorKind::Ambiguous, only_key),
        4 | 13 => return failed(ErrorKind::Ambiguous, named),
        5 => return failed(ErrorKind::Unavailable, nothing),
        6 => return failed(ErrorKind::OfferUnavailable, nothing),
        7 => return failed(ErrorKind::OfferChanged, nothing),
        8 => return failed(ErrorKind::Pending, nothing),
        9 => reference = found,
        10 => status = Status::Unknown,
        11 => status = Status::Rejected,
        12 => status = Status::Cancelled,
        _ => {}
    }
    let price = again(state.strip_prefix("again of ").unwrap_or(&state)).ok();
    let mut price = price.map(|quote| Price {
        amount: quote.total_amount,
        currency: quote.currency,
    });
    match (bits(14, 6), &mut price) {
        (0, _) => price = None,
        (2, Some(price)) => price.amount = thousandths(price.amount, 1070),
        (3, Some(price)) => price.currency = "GBP".to_owned(),
        (4, Some(price)) => price.amount = thousandths(price.amount, 900),
        (5, Some(price)) => price.currency = price.currency.to_lowercase(),
        _ => {}
    }
    Ok(Booking {
        reference,
        status,
        supplier_status: String::new(),
        payment_status: None,
        hotel_confirmation_number: (bits(12, 3) == 1).then(|| format!(" HCN {id} ")),
        price,
        bed: (bits(17, 3) == 0).then(|| BedChoice {
            id: "9".to_owned(),
            description: "Booked <bed>".to_owned(),
        }),
        raw: Vec::new(),
    })
}

pub fn retrieve(supplier: &str, account: i64, reference: &Reference) -> abeds_supplier::Result<Option<Snapshot>> {
    let state = String::from_utf8(reference.state.clone()).unwrap();
    ASKED.lock().unwrap().push(json!({
        "supplier": supplier,
        "account": account,
        "what": "retrieve",
        "state": state,
        "id": reference.id.as_deref().unwrap_or_default(),
        "key": masked(reference.lookup_key.as_deref().unwrap_or_default()),
    }));
    if let Some(found) = super::cancel::found(reference) {
        return found;
    }
    let (status, supplier_status) = match (number(&format!("retrieve|{state}")) >> 3) % 7 {
        0 => return Err(Error::new(ErrorKind::Unavailable, "made up")),
        1 => return Ok(None),
        2 => (Status::Confirmed, "Booked & <paid>"),
        3 => (Status::Confirmed, ""),
        4 => (Status::Cancelled, "XX"),
        5 => (Status::Rejected, ""),
        _ => (
            Status::Unknown,
            "ein neues Wort für etwas, das länger ist als die Spalte, in der es steht: äöü",
        ),
    };
    Ok(Some(Snapshot {
        reference: reference.clone(),
        status,
        supplier_status: supplier_status.to_owned(),
        payment_status: None,
        partially_cancelled: false,
        rooms: Vec::new(),
        hotel_confirmation_number: None,
        property_id: None,
        checkin: Timestamp::now().strftime("%F").to_string(),
        checkout: String::new(),
        lead_guest: String::new(),
        total_amount: 0.0,
        currency: String::new(),
        cancel_penalties: Vec::new(),
        bed: None,
        nonrefundable_ranges: Vec::new(),
        raw: Vec::new(),
    }))
}
