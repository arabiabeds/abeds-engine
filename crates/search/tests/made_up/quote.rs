//! The other half of a made-up supplier: it confirms prices. Its answers follow from the state of the
//! offers alone, and the Go recorder has the same one: see `parity_made_up_quote.go`.

use std::sync::Mutex;

use abeds_supplier::{
    BedChoice, Board, CancelPenalty, Confirmation, Error, ErrorKind, Quote, QuoteRoom, Refundability,
    RevalidationRequest, TaxLine,
};
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

use super::number;

/// Every question, in their order. The tests of a file that reads it must take turns.
pub static ASKED: Mutex<Vec<Value>> = Mutex::new(Vec::new());

/// The clock of the service under test, when it is not the real one.
pub static NOW: Mutex<Option<Timestamp>> = Mutex::new(None);

pub fn asked(supplier: &str, account: i64, what: &str, states: &[&[u8]], request: &RevalidationRequest) -> Vec<String> {
    let states = states.iter().map(|state| String::from_utf8(state.to_vec()).unwrap());
    let states: Vec<String> = states.collect();
    ASKED.lock().unwrap().push(json!({
        "supplier": supplier,
        "account": account,
        "what": what,
        "states": states,
        "property_id": request.property_id,
        "room_id": request.room_id,
        "rate_id": request.rate_id,
        "checkin": request.checkin,
        "checkout": request.checkout,
        "occupancy": request.occupancy,
        "currency": request.currency,
    }));
    states
}

/// A requested room in ten-thousandths of the currency.
struct PricedRoom {
    rate: String,
    index: i64,
    units: i64,
}

fn amount(units: i64) -> f64 {
    units as f64 / 10_000.0
}

fn taxes(units: i64, currency: &str) -> Vec<TaxLine> {
    let line = |kind: &str, name: &str, amount, currency: &str| TaxLine {
        kind: kind.to_owned(),
        name: name.to_owned(),
        amount,
        currency: currency.to_owned(),
        ..Default::default()
    };
    vec![
        line("tax", "Şehir vergisi", amount(units / 7), currency),
        TaxLine {
            description: "Pool & <gym>".to_owned(),
            included: true,
            ..line("fee", "Resort", 7.125, currency)
        },
        TaxLine {
            local_amount: 12.375,
            local_currency: "SAR".to_owned(),
            ..line("fee", "Parking", 3.3, "USD")
        },
    ]
}

fn refundability(place: u64) -> Option<Refundability> {
    match place {
        0 => None,
        1 => Some(Refundability::Refundable),
        2 => Some(Refundability::NonRefundable),
        _ => Some(Refundability::PartiallyRefundable),
    }
}

pub fn quote(states: &[String]) -> abeds_supplier::Result<Quote> {
    if let Some(quoted) = states[0].strip_prefix("quote of ") {
        return super::book::again(quoted);
    }
    let hash = number(&format!("quote|{}", states.join("&")));
    let bits = |at: u32, count: u64| (hash >> at) % count;
    let outcome = bits(3, 30) as usize;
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

    let mut rooms = Vec::new();
    let mut currency = "";
    let (mut bed, mut nights, mut total) = (0, 0, 0);
    for state in states {
        let part: Vec<&str> = state.split('|').collect();
        let whole = |at: usize| part[at].parse::<i64>().unwrap();
        let units = whole(2) * 100 * [1000, 1000, 900, 1070, 333][bits(8, 5) as usize] / 1000;
        total += units;
        (bed, currency, nights) = (whole(1), part[3], whole(5));
        let room = |index, units| PricedRoom {
            rate: part[0].to_owned(),
            index,
            units,
        };
        if !part[4].is_empty() {
            rooms.push(room(whole(4), units));
            continue;
        }
        let each = units / whole(6);
        for index in 0..whole(6) {
            let rest = if index == 0 { units - each * whole(6) } else { 0 };
            rooms.push(room(index, each + rest));
        }
    }
    match outcome {
        6 => currency = "GBP",
        7 => total = -total,
        _ => {}
    }

    let now = NOW.lock().unwrap().unwrap_or_else(Timestamp::now);
    let expires_at = match bits(25, 4) {
        _ if outcome == 9 => Some(now - SignedDuration::from_mins(1)),
        1 => Some(now + SignedDuration::from_mins(5)),
        2 => Some(now + SignedDuration::from_hours(2)),
        _ => None,
    };
    let window = |start: &str| CancelPenalty {
        start: start.to_owned(),
        ..Default::default()
    };
    let cancel_penalties = vec![
        CancelPenalty {
            end: "2027-05-25T10:00:00+03:00".to_owned(),
            percent: 50.0,
            ..window("2027-05-20T10:00:00Z")
        },
        CancelPenalty {
            end: "2027-05-28T10:00:00Z".to_owned(),
            amount: amount(total / 3),
            currency: currency.to_owned(),
            ..window("2027-05-25T10:00:00+03:00")
        },
        CancelPenalty {
            nights: 1,
            ..window("2027-05-28T10:00:00Z")
        },
    ];
    let mut stated = stated(&rooms, bits(13, 4), nights, currency);
    // And some forget one.
    if stated.len() > 1 && bits(31, 9) == 0 {
        stated.remove(0);
    }
    let mut tax_lines = taxes(total, currency);
    tax_lines.truncate(match bits(27, 5) {
        lines @ 0..3 => lines as usize + 1,
        _ => 0,
    });
    Ok(Quote {
        nightly_amount: amount(total / nights),
        total_amount: amount(total),
        currency: currency.to_owned(),
        refundable: bits(19, 2) == 0,
        refundability: refundability(bits(21, 4)),
        cancellation_policy: ["", "Free until the week before <arrival>."][bits(20, 2) as usize].to_owned(),
        cancel_penalties: if bits(17, 3) > 0 { cancel_penalties } else { Vec::new() },
        cancel_deadline: match bits(23, 3) {
            0 => "",
            1 => "2027-05-20T10:00:00Z",
            _ => "2027-05-20T10:00:00+03:30",
        }
        .to_owned(),
        confirmation: match bits(18, 2) {
            _ if outcome == 8 => None,
            0 => Some(Confirmation::Instant),
            _ => Some(Confirmation::OnRequest),
        },
        expires_at,
        remarks: if bits(29, 3) == 0 {
            vec!["Bring <a passport>".to_owned(), "No pets".to_owned()]
        } else {
            Vec::new()
        },
        bed: (bed > 0 && bits(30, 3) > 0).then(|| BedChoice {
            id: bed.to_string(),
            description: format!("Confirmed bed {bed}"),
        }),
        nonrefundable_ranges: Vec::new(),
        tax_lines,
        rooms: stated,
        state: format!("quote of {}", states.join("&")).into_bytes(),
    })
}

/// Some suppliers state no room, some only the prices, some price the rooms only together.
fn stated(rooms: &[PricedRoom], style: u64, nights: i64, currency: &str) -> Vec<QuoteRoom> {
    if style == 0 {
        return Vec::new();
    }
    let state = |room: &PricedRoom| {
        let hash = number(&format!("{}|{}", room.rate, room.index));
        let bits = |at: u32, count: u64| (hash >> at) % count;
        let is_priced = style != 2;
        // Only a supplier with more to say than the price gets to say it.
        let says = |at: u32, count: u64| style != 3 && bits(at, count) == 0;
        let text = |text: String| if style == 3 { String::new() } else { text };
        QuoteRoom {
            room_index: room.index as usize,
            room_id: text(format!("their-{}", room.rate)),
            room_name: text("Confirmed <room>".to_owned()),
            rate_id: text(format!("{}-room", room.rate)),
            board: (bits(5, 6) as usize)
                .checked_sub(1)
                .filter(|_| style != 3)
                .map(|board| Board::ALL[board]),
            adults: if says(11, 2) { 3 } else { 0 },
            children_ages: if says(11, 2) { vec![4] } else { Vec::new() },
            nightly_amount: if is_priced { amount(room.units / nights) } else { 0.0 },
            total_amount: if is_priced { amount(room.units) } else { 0.0 },
            refundable: bits(3, 2) == 0,
            refundability: refundability(bits(8, 4)).filter(|_| style != 3),
            cancellation_policy: text(format!("Ask for room {}", room.index)),
            cancel_deadline: if says(13, 2) {
                format!("2027-05-{}T12:00:00+03:30", 10 + room.index)
            } else {
                String::new()
            },
            cancel_penalties: if says(15, 3) {
                vec![CancelPenalty {
                    start: "2027-05-10T12:00:00+03:30".to_owned(),
                    amount: amount(room.units / 2),
                    currency: currency.to_owned(),
                    ..Default::default()
                }]
            } else {
                Vec::new()
            },
            tax_lines: if says(17, 3) {
                taxes(room.units, currency)
            } else {
                Vec::new()
            },
            remarks: if says(19, 3) {
                vec!["Of the room".to_owned()]
            } else {
                Vec::new()
            },
        }
    };
    rooms.iter().map(state).collect()
}
