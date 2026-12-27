//! Books a quote.
//!
//! The token decides what is booked: the hotel, the room, the dates, the price and the supplier are
//! those of the quote. What the client repeats of them is not even read, except for a made-up rate of a
//! test credential, which has no token.
//!
//! A test credential goes through the same checks and gets an answer of the same form. No supplier is
//! called for it and nothing is stored.

use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use abeds_db::booking_room::BookingRoom;
use abeds_db::bookings::Booking;
use abeds_db::properties;
use abeds_foundation::error::ApiError;
use abeds_search::request::check_checkin;
use abeds_search::{round2, sandbox};
use abeds_sessionlog::{Kind, Recorder, Relation};
use abeds_supplier::{Confirmation, Refundability};
use regex::Regex;
use serde::Deserialize;
use serde_json::json;

use crate::failure::Failure;
use crate::guests::{self, Guest, RoomGuests};
use crate::stay::{Named, invalid};
use crate::test_bookings::TEST_ITINERARY;
use crate::test_mode::TestHold;
use crate::{BookingService, Buyer, test_mode};

/// What the token of a test quote begins with.
pub(crate) const TEST_TOKEN: &str = "TEST-HOLD-";

/// The names are those of the JSON body.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct CreateRequest {
    pub property_id: String,
    pub room_id: String,
    pub rate_id: String,
    pub checkin: String,
    pub checkout: String,
    pub occupancy: i64,
    pub currency: String,
    /// The older name of `prebook_token`.
    pub hold_token: String,
    pub prebook_token: String,
    pub guest: Guest,
    pub special_instructions: String,
    pub rooms: Vec<RoomGuests>,
    /// The client's own name for the booking, by which a repeated create is recognized.
    pub client_reference: String,
    /// The most the supplier may charge by now, in the currency of the quote. Only the retail site sets it: what the
    /// root agency pays us. Everybody else is booked up to the price of the quote.
    #[serde(skip)]
    pub most: Option<f64>,
}

/// The answer to a create.
#[derive(Clone, Debug)]
pub struct Created {
    pub booking: Booking,
    /// The guest of a test booking as it was sent, with the address, the title and the birth date. Of a
    /// real booking only the supplier knows them.
    pub test_guest: Option<Guest>,
    /// An earlier create made this booking.
    pub is_replay: bool,
    pub message: &'static str,
    pub took: Duration,
}

impl Created {
    pub(crate) fn new(booking: Booking, started: Instant) -> Self {
        let message = match booking.status.as_str() {
            "PENDING" => "Booking accepted, pending supplier confirmation.",
            _ => "Booking confirmed.",
        };
        Self {
            booking,
            test_guest: None,
            is_replay: false,
            message,
            took: started.elapsed(),
        }
    }

    pub(crate) fn replay(booking: Booking, started: Instant) -> Self {
        Self {
            is_replay: true,
            ..Self::new(booking, started)
        }
    }
}

/// A request that was checked as far as that is possible without its hold.
pub(crate) struct Draft {
    pub guest: Guest,
    pub rooms: Vec<RoomGuests>,
    pub special_instructions: String,
    pub client_reference: Option<String>,
    pub most: Option<f64>,
}

impl BookingService {
    pub async fn create(self: &Arc<Self>, buyer: &Buyer, request: CreateRequest) -> Result<Created, ApiError> {
        let started = Instant::now();
        let now = (self.clock)();
        let token = Token::named(&request.hold_token, &request.prebook_token)?.text;
        let named = Named {
            property_id: &request.property_id,
            room_id: &request.room_id,
            rate_id: &request.rate_id,
            checkin: &request.checkin,
            checkout: &request.checkout,
            occupancy: request.occupancy,
            currency: &request.currency,
        };
        let names_test_rate = request.rate_id.starts_with(sandbox::ID_PREFIX);
        if token.is_empty() || names_test_rate {
            named.check(now)?;
        }
        let books_test_guest = buyer.books_test_guests();
        let mut rooms = request.rooms.clone();
        guests::check(&mut rooms, books_test_guest, now)?;
        let client_reference = client_reference(&request.client_reference)?;
        let guest = || request.guest.clone().checked(books_test_guest, now);
        let draft = |guest| Draft {
            guest,
            rooms,
            special_instructions: request.special_instructions.clone(),
            client_reference,
            most: request.most,
        };

        if !buyer.is_test {
            return self.book_held(buyer, draft(guest()?), &token, started).await;
        }
        let created = if token.starts_with(TEST_TOKEN) && !names_test_rate {
            self.book_test_hold(buyer, draft(guest()?), &token).await?
        } else {
            let (rate, confirmation) = self.test_rate(&named).await?;
            with_draft(rate, draft(guest()?), confirmation)
        };
        self.finish_test(buyer, created, started).await
    }

    /// A made-up rate as a booking. It is priced again from what the client sent.
    async fn test_rate(&self, named: &Named<'_>) -> Result<(Booking, Confirmation), ApiError> {
        let stay = named.check((self.clock)())?;
        let found = test_mode::find(named, &stay, &self.search.amenities()).await?;
        let refundable = found.rate.is_refundable();
        let (property_name, _) = names(&found.property_id, &found.room_id, &mut []).await;
        let room = BookingRoom {
            room_id: found.room_id.clone(),
            room_name: found.room_name.clone(),
            rate_plan_id: named.rate_id.to_owned(),
            adults: named.occupancy,
            total_amount: found.rate.total,
            refundable,
            refundability: Refundability::of(refundable).as_str().to_owned(),
            ..Default::default()
        };
        let booking = Booking {
            property_id: found.property_id,
            property_name,
            room_id: found.room_id,
            room_name: found.room_name,
            rate_id: named.rate_id.to_owned(),
            checkin: stay.checkin,
            checkout: stay.checkout,
            adults: named.occupancy,
            total: found.rate.total,
            currency: stay.currency,
            refundable,
            rooms: vec![room],
            ..Default::default()
        };
        Ok((booking, found.confirmation))
    }

    /// Books the quote of a rate from a real search, without its supplier.
    async fn book_test_hold(&self, buyer: &Buyer, draft: Draft, token: &str) -> Result<Created, ApiError> {
        let now = (self.clock)();
        let hold = self.test_holds.take(token, &buyer.tenant, now, |hold| {
            self.check_access(buyer, &hold.supplier_code)
        });
        let hold = hold.ok_or(Failure::OfferUnavailable)??;
        check_checkin(hold.checkin, now)?;
        let count = hold.rooms.len();
        guests::fit(&draft.rooms, &hold.rooms, count)?;
        let TestHold {
            hotel_id,
            property_id,
            room_id,
            mut rooms,
            confirmation,
            ..
        } = hold;
        for room in &mut rooms {
            room.nightly_amount = round2(room.nightly_amount);
            room.total_amount = round2(room.total_amount);
        }
        let (property_name, room_name) = names(&property_id, &room_id, &mut rooms).await;
        guests::name(&mut rooms, &draft.rooms);
        let booking = Booking {
            property_id: if hotel_id.is_empty() { property_id } else { hotel_id },
            property_name,
            room_id,
            room_name,
            rate_id: hold.rate_id,
            checkin: hold.checkin,
            checkout: hold.checkout,
            adults: hold.adults.into(),
            total: round2(hold.total),
            currency: hold.currency,
            refundable: hold.refundable,
            rooms,
            ..Default::default()
        };
        Ok(Created {
            message: "Sandbox booking simulated successfully. No supplier was called and nothing was written; use \
                      a live credential to book for real.",
            ..with_draft(booking, draft, confirmation)
        })
    }

    /// Gives a test booking its ids and its place in the session log, where it is found by its itinerary
    /// like a real one.
    async fn finish_test(&self, buyer: &Buyer, mut created: Created, started: Instant) -> Result<Created, ApiError> {
        let booking = &mut created.booking;
        booking.itinerary_id = format!("{TEST_ITINERARY}{}", itinerary_id());
        booking.booking_id = format!("TEST-BKG-{}", booking_number());
        booking.created_at = (self.clock)();
        booking.updated_at = booking.created_at;
        if let Some(recorder) = &buyer.recorder {
            booking.session_id = recorder.id().await.to_string();
            log_booking(recorder, booking, None).await;
        }
        self.remember(buyer, &created);
        created.took = started.elapsed();
        Ok(created)
    }
}

/// A test booking with what the client sent. The message is that of a made-up rate.
fn with_draft(booking: Booking, draft: Draft, confirmation: Confirmation) -> Created {
    let booking = Booking {
        status: match confirmation {
            Confirmation::Instant => "CONFIRMED".to_owned(),
            Confirmation::OnRequest => "PENDING".to_owned(),
        },
        room_count: booking.rooms.len() as i64,
        guest_first_name: draft.guest.first_name.clone(),
        guest_last_name: draft.guest.last_name.clone(),
        guest_email: draft.guest.email.clone(),
        guest_phone: draft.guest.phone.clone(),
        special_instructions: draft.special_instructions,
        client_reference: draft.client_reference.unwrap_or_default(),
        ..booking
    };
    Created {
        booking,
        test_guest: Some(draft.guest),
        is_replay: false,
        message: "Sandbox booking simulated successfully. Nothing was written to the database; use a live \
                  credential to persist a booking.",
        took: Duration::ZERO,
    }
}

/// The names of the property and of the room, and those of `rooms` that the supplier left without one.
/// A booking does not fail for a missing name.
pub(crate) async fn names(property_id: &str, room_id: &str, rooms: &mut [BookingRoom]) -> (String, String) {
    let room_ids: Vec<&str> = std::iter::once(room_id)
        .chain(rooms.iter().map(|room| room.room_id.as_str()))
        .collect();
    let (property_name, names) = properties::names(property_id, &room_ids).await.unwrap_or_else(|error| {
        tracing::error!(%error, property_id, "a booking gets no names");
        Default::default()
    });
    let name = |room_id: &str| names.get(room_id).cloned().unwrap_or_default();
    for room in rooms.iter_mut().filter(|room| room.room_name.is_empty()) {
        room.room_name = name(&room.room_id);
    }
    (property_name, name(room_id))
}

/// Ties the session to the booking it made and shows in the list what it was about.
pub(crate) async fn log_booking(recorder: &Recorder, booking: &Booking, supplier_code: Option<&str>) {
    let mut summary = json!({
        "property_id": booking.property_id,
        "property_name": booking.property_name,
        "checkin": booking.checkin.to_string(),
        "checkout": booking.checkout.to_string(),
    });
    if let Some(code) = supplier_code {
        summary["supplier"] = code.into();
    }
    let serde_json::Value::Object(summary) = summary else {
        unreachable!("it was just written as an object");
    };
    recorder.link(&booking.itinerary_id, Relation::Created).await;
    recorder.set_kind(Kind::Booking).await;
    recorder.summarize(summary).await;
}

/// The token of a quote, which a client can send under two names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Token {
    /// Empty when there is none.
    pub text: String,
    /// It came under the newer name only.
    is_prebook: bool,
}

impl Token {
    pub fn named(hold: &str, prebook: &str) -> Result<Self, ApiError> {
        let (hold, prebook) = (hold.trim(), prebook.trim());
        if !hold.is_empty() && !prebook.is_empty() && hold != prebook {
            let message = "prebook_token and hold_token are both sent and differ; hold_token is an alias of \
                           prebook_token, send one of them";
            return Err(invalid("prebook_token", message));
        }
        let is_prebook = hold.is_empty() && !prebook.is_empty();
        Ok(Self {
            text: if is_prebook { prebook } else { hold }.to_owned(),
            is_prebook,
        })
    }

    /// An error about the token, under the name the client knows it by.
    pub fn as_sent(&self, error: ApiError) -> ApiError {
        if self.is_prebook && error.field == "hold_token" {
            return error.with_field("prebook_token");
        }
        error
    }
}

fn client_reference(sent: &str) -> Result<Option<String>, ApiError> {
    static PRINTABLE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[\p{L}\p{M}\p{N}\p{P}\p{S} ]{0,64}$").expect("the pattern is fixed"));
    let reference = sent.trim();
    if !PRINTABLE.is_match(reference) {
        let message = "client_reference is at most 64 printable characters";
        return Err(invalid("client_reference", message));
    }
    Ok((!reference.is_empty()).then(|| reference.to_owned()))
}

/// Eleven digits that begin with 10. The hotel and the guest read them out on the phone.
pub(crate) fn itinerary_id() -> String {
    let random = u64::from_be_bytes(random());
    format!("10{}", 100_000_000 + random % 899_999_999)
}

/// The random part of a booking id.
pub(crate) fn booking_number() -> String {
    hex::encode_upper(random::<5>())
}

fn random<const BYTES: usize>() -> [u8; BYTES] {
    let mut bytes = [0; BYTES];
    getrandom::fill(&mut bytes).expect("the system has random numbers");
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_has_two_names() {
        let sent = |hold: &str, prebook: &str| {
            let token = Token::named(hold, prebook).map_err(|error| error.field)?;
            let field = token.as_sent(invalid("hold_token", "")).field;
            Ok((token.text, field))
        };
        let named = |text: &str, field: &str| Ok((text.to_owned(), field.to_owned()));
        assert_eq!(sent("", " "), named("", "hold_token"));
        assert_eq!(sent(" a ", ""), named("a", "hold_token"));
        assert_eq!(sent(" ", "a"), named("a", "prebook_token"));
        assert_eq!(sent("a", " a"), named("a", "hold_token"));
        assert_eq!(sent("a", "b"), Err("prebook_token".to_owned()));
    }

    #[test]
    fn a_reference_can_be_read() {
        let check = |sent: &str| client_reference(sent).map_err(|error| error.field);
        assert_eq!(check("  "), Ok(None));
        assert_eq!(check(" Sipariş №7 (٣) "), Ok(Some("Sipariş №7 (٣)".into())));
        assert_eq!(check(&"ü".repeat(64)), Ok(Some("ü".repeat(64))));
        for bad in [&"a".repeat(65), "a\tb", "a\nb", "a\u{a0}b", "a\u{200b}b"] {
            assert_eq!(check(bad), Err("client_reference".into()), "{bad:?}");
        }
    }

    #[test]
    fn ids_have_their_form() {
        for _ in 0..100 {
            let id = itinerary_id();
            assert!(id.len() == 11 && id.starts_with("10") && !id.starts_with("100"), "{id}");
            assert_eq!(booking_number().len(), 10);
        }
    }
}
