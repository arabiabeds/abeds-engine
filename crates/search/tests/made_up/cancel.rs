//! The cancelling half of a made-up supplier. What it answers is written in the state of the booking
//! itself, as JSON, so that a test says what happens at its supplier. The Go recorder has the same one: see
//! `parity_made_up_cancel.go`.

use abeds_supplier::{
    CancelQuote, CancelResult, CancelRoomsError, Error, ErrorKind, PartialCancel, Reference, RoomCancelOutcome,
    RoomCancelQuote, RoomDetailsChange, RoomsCancelQuote, RoomsCancelResult, Snapshot, Status,
};
use serde::Deserialize;
use serde_json::json;

use super::quote::ASKED;

/// An answer that is left out is the refusal of an unusable state.
#[derive(Default, Deserialize)]
#[serde(default)]
struct State {
    cancel: Option<Figures>,
    quote: Option<Figures>,
    rooms: Option<Rooms>,
    rooms_quote: Vec<Figures>,
    /// The name of an error, or nothing when a room can be changed.
    details: String,
    /// What a lookup finds. Without it the state itself decides that.
    retrieve: Option<Found>,
}

/// A booking as its supplier has it, or the name of an error.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Found {
    error: String,
    missing: bool,
    status: String,
    supplier_status: String,
    total: f64,
    currency: String,
    hcn: String,
    /// The reference it answers with. Without both it answers with the one it was asked by.
    id: String,
    state: String,
    /// It answers with no reference at all.
    silent: bool,
}

/// The answer to a lookup that is written in the state, if there is one.
pub fn found(reference: &Reference) -> Option<abeds_supplier::Result<Option<Snapshot>>> {
    let found = serde_json::from_slice::<State>(&reference.state).ok()?.retrieve?;
    if !found.error.is_empty() {
        return Some(Err(failure(&found.error)));
    }
    if found.missing {
        return Some(Ok(None));
    }
    let text = |text: String| (!text.is_empty()).then_some(text);
    let mut answered = reference.clone();
    if found.silent || !found.id.is_empty() || !found.state.is_empty() {
        answered = Reference {
            id: text(found.id),
            lookup_key: reference.lookup_key.clone().filter(|_| !found.silent),
            state: found.state.into_bytes(),
        };
    }
    let status = [
        Status::Confirmed,
        Status::Pending,
        Status::OnRequest,
        Status::PendingPayment,
        Status::Rejected,
        Status::Failed,
        Status::Cancelled,
    ];
    let status = status.into_iter().find(|status| status.as_str() == found.status);
    Some(Ok(Some(Snapshot {
        reference: answered,
        status: status.unwrap_or(Status::Unknown),
        supplier_status: found.supplier_status,
        payment_status: None,
        partially_cancelled: false,
        rooms: Vec::new(),
        hotel_confirmation_number: text(found.hcn),
        property_id: None,
        checkin: String::new(),
        checkout: String::new(),
        lead_guest: String::new(),
        total_amount: found.total,
        currency: found.currency,
        cancel_penalties: Vec::new(),
        bed: None,
        nonrefundable_ranges: Vec::new(),
        raw: Vec::new(),
    })))
}

/// What a supplier gives back and keeps, or the name of an error.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Figures {
    error: String,
    refused: bool,
    refund: Option<f64>,
    penalty: Option<f64>,
    currency: String,
    deadline: String,
}

/// An answer to the cancellation of rooms. The figures are by room; the lists name rooms that the answer
/// gets wrong, or that an incomplete one is about.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Rooms {
    error: String,
    figures: Vec<Figures>,
    refused: bool,
    all_gone: bool,
    already: Vec<usize>,
    live: Vec<usize>,
    missing: Vec<usize>,
    extra: Vec<usize>,
    cancelled: Vec<usize>,
    unknown: Vec<usize>,
    unexpected: Vec<usize>,
}

fn failure(name: &str) -> Error {
    let kind = match name {
        "unavailable" => ErrorKind::Unavailable,
        "offer_unavailable" => ErrorKind::OfferUnavailable,
        "offer_changed" => ErrorKind::OfferChanged,
        "rejected" => ErrorKind::Rejected,
        "ambiguous" => ErrorKind::Ambiguous,
        "pending" => ErrorKind::Pending,
        "not_supported" => ErrorKind::NotSupported,
        "partial_not_allowed" => ErrorKind::PartialCancelNotAllowed,
        name => panic!("{name} is no failure"),
    };
    Error::new(kind, "made up <cancel>")
}

impl Figures {
    fn result(&self) -> abeds_supplier::Result<CancelResult> {
        if !self.error.is_empty() {
            return Err(failure(&self.error));
        }
        Ok(CancelResult {
            cancelled: !self.refused,
            refund_amount: self.refund,
            penalty_amount: self.penalty,
            currency: self.currency.clone(),
        })
    }

    fn quote(&self) -> abeds_supplier::Result<CancelQuote> {
        let result = self.result()?;
        Ok(CancelQuote {
            penalty_amount: result.penalty_amount.unwrap_or_default(),
            refund_amount: result.refund_amount,
            currency: result.currency,
            deadline: (!self.deadline.is_empty()).then(|| self.deadline.parse().unwrap()),
        })
    }
}

/// One supplier account, and the booking it is asked about.
pub struct Asked<'a> {
    pub supplier: &'a str,
    pub account: i64,
    pub reference: &'a Reference,
}

impl Asked<'_> {
    fn state(&self, what: &str, rooms: Option<&[usize]>, reason: &str) -> State {
        let reference = self.reference;
        ASKED.lock().unwrap().push(json!({
            "supplier": self.supplier,
            "account": self.account,
            "what": what,
            "id": reference.id.as_deref().unwrap_or_default(),
            "key": reference.lookup_key.as_deref().unwrap_or_default(),
            "rooms": rooms,
            "reason": reason,
        }));
        match reference.state.as_slice() {
            [] => State::default(),
            state => serde_json::from_slice(state).unwrap(),
        }
    }

    pub fn quote(&self) -> abeds_supplier::Result<CancelQuote> {
        let answer = self.state("cancellation_quote", None, "").quote;
        answer.ok_or_else(|| failure("unavailable"))?.quote()
    }

    pub fn cancel(&self, reason: &str) -> abeds_supplier::Result<CancelResult> {
        let answer = self.state("cancel", None, reason).cancel;
        answer.ok_or_else(|| failure("unavailable"))?.result()
    }

    pub fn change_room_details(&self, change: &RoomDetailsChange) -> abeds_supplier::Result<()> {
        let state = self.state("change_room_details", Some(&[change.room_index]), "");
        let mut asked = ASKED.lock().unwrap();
        let asked = asked.last_mut().unwrap();
        asked["given_name"] = json!(change.given_name);
        asked["family_name"] = json!(change.family_name);
        asked["special_request"] = json!(change.special_request);
        match state.details.as_str() {
            "" => Ok(()),
            name => Err(failure(name)),
        }
    }

    pub fn quote_rooms(&self, rooms: &[usize]) -> abeds_supplier::Result<RoomsCancelQuote> {
        let figures = self.state("cancellation_quote_rooms", Some(rooms), "").rooms_quote;
        let quote = |&room_index: &usize| {
            let figures = figures.get(room_index).ok_or_else(|| failure("unavailable"))?;
            let quote = figures.quote()?;
            Ok(RoomCancelQuote { room_index, quote })
        };
        let rooms: Vec<_> = rooms.iter().map(quote).collect::<abeds_supplier::Result<_>>()?;
        let quotes = || rooms.iter().map(|room| &room.quote);
        Ok(RoomsCancelQuote {
            total: CancelQuote {
                penalty_amount: quotes().map(|quote| quote.penalty_amount).sum(),
                refund_amount: quotes().map(|quote| quote.refund_amount).sum(),
                currency: quotes().next_back().unwrap().currency.clone(),
                deadline: quotes().filter_map(|quote| quote.deadline).min(),
            },
            rooms,
        })
    }

    pub fn cancel_rooms(&self, rooms: &[usize], reason: &str) -> Result<RoomsCancelResult, CancelRoomsError> {
        let answer = self.state("cancel_rooms", Some(rooms), reason).rooms;
        let answer = answer.ok_or_else(|| failure("unavailable"))?;
        if answer.error == "incomplete" {
            return Err(CancelRoomsError::Incomplete(Box::new(PartialCancel {
                cancelled: answer.cancelled,
                not_cancelled: answer.live,
                unknown: answer.unknown,
                unexpected: answer.unexpected,
                cause: None,
            })));
        }
        if !answer.error.is_empty() {
            return Err(failure(&answer.error).into());
        }
        let named = rooms.iter().chain(&answer.extra);
        let outcome = |&room_index: &usize| {
            let result = match answer.figures.get(room_index) {
                Some(figures) => figures.result()?,
                None => Figures::default().result()?,
            };
            Ok(RoomCancelOutcome {
                room_index,
                already_cancelled: answer.already.contains(&room_index),
                result: CancelResult {
                    cancelled: !answer.live.contains(&room_index),
                    ..result
                },
            })
        };
        let rooms = named.filter(|room| !answer.missing.contains(room)).map(outcome);
        Ok(RoomsCancelResult {
            total: CancelResult {
                cancelled: !answer.refused,
                refund_amount: Some(0.0),
                penalty_amount: Some(0.0),
                currency: String::new(),
            },
            booking_cancelled: answer.all_gone,
            rooms: rooms.collect::<abeds_supplier::Result<_>>()?,
        })
    }
}
