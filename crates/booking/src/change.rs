//! Moves a booking to another stay: other dates, another room, other guests.
//!
//! No supplier can do that with a booking it has. So the client searches and quotes the new stay as usual,
//! reads what the change would cost, and accepts it:
//!
//! ```text
//! basis     both sides checked       nothing has happened yet
//! row       written                  no second change of the same booking from here on
//! new stay  booked                   when that fails, the old booking is as it was
//! old stay  cancelled                only once the new one is confirmed
//! row       finished
//! ```
//!
//! The order is what matters: a guest is never without a room. When the hotel still has to confirm the new
//! stay, the old booking waits for it. When the old booking cannot be cancelled, the guest has two, and our
//! operations settle that: a new booking is never taken back.
//!
//! From the row on it all runs [to the end](crate::to_the_end), even when the client hangs up.

mod linked;

use std::sync::Arc;
use std::time::{Duration, Instant};

use abeds_db::booking_changes::{self, Change, Ending, NewChange, Status};
use abeds_db::booking_room::BookingRoom;
use abeds_db::bookings::Booking;
use abeds_db::holds::{self, Hold};
use abeds_db::hotels;
use abeds_db::incidents::{self, Incident};
use abeds_foundation::error::{ApiError, Code};
use abeds_search::request::check_checkin;
use abeds_search::round2;
use abeds_sessionlog::{Kind, Relation};
use abeds_supplier::Confirmation;
use jiff::Timestamp;
use jiff::civil::Date;
use laravel::db;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::booked::Itinerary;
use crate::cancel::{CancelTerms, Cancelled};
use crate::create::{CreateRequest, Token};
use crate::failure::{Failure, failed};
use crate::guests::{self, Guest, RoomGuests};
use crate::quote::random_hex;
use crate::refund::{active_total, is_cancelled};
use crate::stay::invalid;
use crate::test_mode::TestHold;
use crate::{BookingService, Buyer, to_the_end};

pub use self::linked::{LinkedEnding, LinkedStay};

/// The new stay may cost this much more than the old one and still count as no dearer.
const PRICE_TOLERANCE: f64 = 0.005;

/// The names are those of the JSON body.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct PreviewRequest {
    /// The older name of `prebook_token`.
    pub hold_token: String,
    /// The quote of the new stay.
    pub prebook_token: String,
}

/// A change the client accepts. What is left out is taken over from the old booking. The names are those
/// of the JSON body.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct StayChange {
    /// The older name of `prebook_token`.
    pub hold_token: String,
    /// The quote of the new stay.
    pub prebook_token: String,
    pub guest: Option<Guest>,
    pub rooms: Vec<RoomGuests>,
    pub special_instructions: Option<String>,
}

/// What a change would cost.
#[derive(Clone, Debug)]
pub struct ChangePreview {
    pub old: Booking,
    pub new: NewStay,
    pub is_test: bool,
    /// What cancelling the old booking costs now.
    pub cancellation: CancelTerms,
    /// The price of the new stay in the currency of the old booking. `None` when there is no rate.
    pub new_total: Option<f64>,
    /// What the client pays on top of what it has paid. Negative when money comes back.
    pub difference: Option<f64>,
    /// The two stays have different currencies, so the figures depend on today's rate.
    pub is_indicative: bool,
    /// Why our rule is against it. Empty when it is not.
    pub refusals: Vec<Refusal>,
    /// Whether [`change`](BookingService::change) refuses what the rule is against.
    pub is_enforced: bool,
    pub message: String,
    pub took: Duration,
}

/// The stay of a quote that is not booked yet.
#[derive(Clone, Debug)]
pub struct NewStay {
    /// Our hotel, or empty when the property belongs to none.
    pub hotel_id: String,
    pub property_id: String,
    pub room_id: String,
    pub checkin: Date,
    pub checkout: Date,
    pub adults: u32,
    pub room_count: usize,
    pub total: f64,
    pub currency: String,
    pub refundable: bool,
    pub confirmation: Confirmation,
    pub expires_at: Timestamp,
    pub rooms: Vec<BookingRoom>,
}

/// One reason our rule has against a change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Refusal {
    pub code: &'static str,
    pub message: String,
}

/// A change that was made: the new stay is booked.
#[derive(Clone, Debug)]
pub struct Changed {
    pub change_id: String,
    pub is_test: bool,
    pub status: &'static str,
    pub old: Itinerary,
    pub new_itinerary_id: String,
    /// `None` while the supplier is being asked whether it has booked.
    pub new: Option<Itinerary>,
    /// `None` as long as the old booking is not known to be cancelled.
    pub cancellation: Option<Cancelled>,
    pub message: String,
    pub took: Duration,
}

#[derive(Clone, Debug)]
pub struct Changes {
    pub changes: Vec<Change>,
    pub took: Duration,
}

/// Both sides of a change, checked.
struct Basis {
    old: Itinerary,
    new: NewStay,
    token: String,
}

/// The new stay, as far as the change goes on from it.
struct Booked {
    itinerary_id: String,
    status: String,
    itinerary: Option<Itinerary>,
}

/// What came of a change whose new stay is booked.
struct Outcome<'a> {
    ending: Ending<'a>,
    /// Its name in the session log.
    note: &'static str,
    /// For the client.
    message: String,
}

impl<'a> Outcome<'a> {
    /// `cancelled` is how the cancellation of the old booking ended. It is `None` while the hotel has not confirmed the
    /// new stay.
    fn of(old: &Booking, new: &'a Booked, cancelled: Option<&'a Result<Cancelled, ApiError>>) -> Self {
        let (old_id, new_id) = (&old.itinerary_id, &new.itinerary_id);
        let waiting = Ending {
            status: Status::AwaitingConfirmation,
            new_itinerary_id: Some(new_id),
            refund: None,
            penalty: None,
            error: "",
        };
        match cancelled {
            None => Self {
                ending: waiting,
                note: "booking_change_awaiting_confirmation",
                message: waits(new, old_id),
            },
            Some(Ok(cancelled)) => Self {
                ending: Ending {
                    status: Status::Completed,
                    refund: Some(cancelled.refund),
                    penalty: Some(kept_of(old, cancelled.refund)),
                    ..waiting
                },
                note: "booking_change_completed",
                message: format!("Booking changed: {new_id} replaces {old_id}. {}", cancelled.message),
            },
            Some(Err(error)) => Self {
                ending: Ending {
                    status: Status::OldCancelUnknown,
                    error: &error.message,
                    ..waiting
                },
                note: "booking_change_old_cancel_unknown",
                message: format!(
                    "The new booking {new_id} is confirmed, but the previous booking {old_id} could not be cancelled \
                     ({}). ArabiaBeds operations will settle it; do not book the stay again.",
                    error.message
                ),
            },
        }
    }
}

impl BookingService {
    /// Reserves nothing and does not use the token up.
    pub async fn preview_change(
        &self,
        buyer: &Buyer,
        itinerary_id: &str,
        request: &PreviewRequest,
    ) -> Result<ChangePreview, ApiError> {
        let started = Instant::now();
        let itinerary_id = itinerary_id.trim();
        let token = Token::named(&request.hold_token, &request.prebook_token)?;
        let preview = async {
            let basis = self.basis(buyer, itinerary_id, &token.text).await?;
            let old = &basis.old.booking;
            let cancellation = self.cancel_terms(buyer, itinerary_id, &rooms_left(old)).await?;
            Ok(self.preview(buyer, basis, cancellation, started))
        };
        preview.await.map_err(|error| token.as_sent(error))
    }

    fn preview(&self, buyer: &Buyer, basis: Basis, cancellation: CancelTerms, started: Instant) -> ChangePreview {
        let Basis { old, new, .. } = basis;
        let old = old.booking;
        let (new_total, is_indicative) = self.new_total(&new, &old.currency);
        let refusals = refusals(&old, new_total, Some(&cancellation));
        let mut preview = ChangePreview {
            is_test: buyer.is_test,
            difference: new_total.map(|total| round2(total - cancellation.refund)),
            is_enforced: self.guards_changes,
            message: String::new(),
            took: Duration::ZERO,
            old,
            new,
            cancellation,
            new_total,
            is_indicative,
            refusals,
        };
        preview.message = preview.in_words();
        preview.took = started.elapsed();
        preview
    }

    /// Books the new stay and gives the old one up.
    pub async fn change(
        self: &Arc<Self>,
        buyer: &Buyer,
        itinerary_id: &str,
        request: StayChange,
    ) -> Result<Changed, ApiError> {
        let started = Instant::now();
        let itinerary_id = itinerary_id.trim();
        let token = Token::named(&request.hold_token, &request.prebook_token)?;
        let changed = async {
            guests::check(&mut request.rooms.clone(), buyer.books_test_guests(), (self.clock)())?;
            let basis = self.basis(buyer, itinerary_id, &token.text).await?;
            if self.guards_changes {
                self.check_rule(buyer, &basis).await?;
            }
            let (service, buyer) = (Arc::clone(self), buyer.clone());
            to_the_end(async move { service.rebook(&buyer, basis, request, started).await }).await
        };
        changed.await.map_err(|error| token.as_sent(error))
    }

    /// Every change the booking was the old or the new side of.
    pub async fn changes(&self, buyer: &Buyer, itinerary_id: &str) -> Result<Changes, ApiError> {
        let started = Instant::now();
        let itinerary_id = itinerary_id.trim();
        self.get(buyer, itinerary_id).await?;
        let changes = if buyer.tests(itinerary_id) {
            Vec::new()
        } else {
            let changes = booking_changes::of_booking(itinerary_id, buyer.client_id.as_deref()).await;
            changes.map_err(|error| failed("booking change list failed", &error))?
        };
        Ok(Changes {
            changes,
            took: started.elapsed(),
        })
    }

    async fn basis(&self, buyer: &Buyer, itinerary_id: &str, token: &str) -> Result<Basis, ApiError> {
        if token.is_empty() {
            let message = "prebook_token (or its alias hold_token) is required: search and prebook the new stay first";
            return Err(invalid("hold_token", message));
        }
        let old = self.get(buyer, itinerary_id).await?;
        let status = &old.booking.status;
        if old.booking.is_cancelled() {
            let message = format!("itinerary {itinerary_id} is already cancelled and cannot be changed");
            return Err(ApiError::conflict(message));
        }
        if !is_standing(&old.booking) {
            let message =
                format!("itinerary {itinerary_id} is {status}; only a CONFIRMED or PENDING booking can be changed");
            return Err(ApiError::conflict(message));
        }
        if let Some(reason) = changing(buyer, itinerary_id).await? {
            return Err(ApiError::conflict(reason));
        }

        let new = self.new_stay(buyer, token).await;
        let new = new.map_err(|error| error.with_field("hold_token"))?;
        check_checkin(new.checkin, (self.clock)())?;
        // A made-up booking is in no real hotel.
        if !buyer.tests(itinerary_id) {
            let is_same = is_same_hotel(&old.booking.property_id, &new).await;
            if !is_same.map_err(|error| failed("booking change hotel lookup failed", &error))? {
                let message = "a booking can only be changed to a stay at the same hotel; to move to another hotel, \
                               book it and cancel this booking";
                return Err(ApiError::new(Code::RuleViolation, message).with_field("hold_token"));
            }
        }
        Ok(Basis {
            old,
            new,
            token: token.to_owned(),
        })
    }

    /// Reads the quote of the new stay and leaves it as it is.
    async fn new_stay(&self, buyer: &Buyer, token: &str) -> Result<NewStay, ApiError> {
        if buyer.is_test {
            let hold = self.test_holds.get(token, &buyer.tenant, (self.clock)());
            let hold = hold.ok_or(Failure::OfferUnavailable)?;
            self.check_access(buyer, &hold.supplier_code)?;
            return Ok(hold.into());
        }
        let hold = holds::find(token, &buyer.tenant).await.map_err(Failure::from)?;
        let hold = hold.ok_or(Failure::OfferUnavailable)?;
        self.check_access(buyer, &hold.supplier_code)?;
        Ok(hold.into())
    }

    /// The price of the new stay in the currency of the old booking, and whether it had to be converted.
    fn new_total(&self, new: &NewStay, currency: &str) -> (Option<f64>, bool) {
        if new.currency.eq_ignore_ascii_case(currency) || new.currency.is_empty() || currency.is_empty() {
            return (Some(round2(new.total)), false);
        }
        (self.convert(new.total, &new.currency, currency).map(round2), true)
    }

    async fn check_rule(&self, buyer: &Buyer, basis: &Basis) -> Result<(), ApiError> {
        let old = &basis.old.booking;
        let itinerary_id = &old.itinerary_id;
        let cancellation = self.cancel_terms(buyer, itinerary_id, &rooms_left(old)).await;
        if let Err(error) = &cancellation {
            let message = &error.message;
            tracing::warn!(
                itinerary_id,
                message,
                "nobody knows what giving a booking up costs; it is not changed"
            );
        }
        let (new_total, _) = self.new_total(&basis.new, &old.currency);
        let refusals = refusals(old, new_total, cancellation.as_ref().ok());
        if refusals.is_empty() {
            return Ok(());
        }
        if let Some(recorder) = &buyer.recorder {
            recorder.set_kind(Kind::Change).await;
            let refused = json!({"itinerary_id": itinerary_id, "refusals": refusals});
            recorder.note("booking_change_refused", fields(refused)).await;
        }
        let messages: Vec<&str> = refusals.iter().map(|refusal| refusal.message.as_str()).collect();
        let codes: Vec<&str> = refusals.iter().map(|refusal| refusal.code).collect();
        let message = format!("itinerary {itinerary_id} cannot be amended: {}", messages.join("; "));
        Err(ApiError::new(Code::RuleViolation, message)
            .with_detail("reasons", &codes)
            .with_detail("refusal_reasons", &refusals))
    }

    async fn rebook(
        self: &Arc<Self>,
        buyer: &Buyer,
        basis: Basis,
        request: StayChange,
        started: Instant,
    ) -> Result<Changed, ApiError> {
        let old_itinerary_id = basis.old.booking.itinerary_id.clone();
        let prefix = if buyer.is_test { "TEST-CHG-" } else { "ABD-CHG-" };
        let change_id = format!("{prefix}{}", random_hex::<6>().to_uppercase());
        if !buyer.is_test {
            self.begin_change(buyer, &basis, &change_id).await?;
        }

        let new = match self.book_new(buyer, &basis, request).await {
            Ok(new) => new,
            Err(error) => return Err(self.not_rebooked(buyer, &change_id, &old_itinerary_id, error).await),
        };
        let new_itinerary_id = new.itinerary_id.clone();
        let mut ids = fields(json!({
            "change_id": change_id,
            "old_itinerary_id": old_itinerary_id,
            "new_itinerary_id": new_itinerary_id,
        }));
        // The create made it the session of a booking.
        if let Some(recorder) = &buyer.recorder {
            recorder.set_kind(Kind::Change).await;
            recorder.link(&old_itinerary_id, Relation::Touched).await;
            recorder.summarize(ids.clone()).await;
        }

        let old = &basis.old.booking;
        // The hotel can still refuse a stay it has not confirmed.
        let cancelled = if new.status.eq_ignore_ascii_case("CONFIRMED") {
            let reason = format!("changed to itinerary {new_itinerary_id}");
            let cancelled = self.cancel(buyer, &old_itinerary_id, &rooms_left(old), &reason).await;
            Some(cancelled)
        } else {
            None
        };
        let Outcome { ending, note, message } = Outcome::of(old, &new, cancelled.as_ref());
        let has_two = ending.status == Status::OldCancelUnknown;
        if has_two {
            ids.insert("error".to_owned(), json!(ending.error));
            tracing::error!(
                change_id,
                old_itinerary_id,
                new_itinerary_id,
                error = ending.error,
                "a guest has two bookings: the new stay is booked and the old one is not cancelled"
            );
        }
        if !buyer.is_test {
            self.end_change(&change_id, &ending).await;
            if has_two {
                leave_to_operations(&old.booking_id, &change_id, &new_itinerary_id, ending.error).await;
            }
        }
        if let Some(recorder) = &buyer.recorder {
            recorder.note(note, ids).await;
        }

        let status = ending.status.as_str();
        let mut old = match self.get(buyer, &old_itinerary_id).await {
            Ok(old) => old,
            Err(_) => basis.old,
        };
        old.links.replaced_by.clone_from(&new_itinerary_id);
        let new = new.itinerary.map(|mut new| {
            new.links.replaces.clone_from(&old_itinerary_id);
            new
        });
        Ok(Changed {
            change_id,
            is_test: buyer.is_test,
            status,
            old,
            new_itinerary_id,
            new,
            cancellation: cancelled.and_then(Result::ok),
            message,
            took: started.elapsed(),
        })
    }

    /// Ends a change whose new stay was not booked. The old booking is as it was, and the client gets the id of the change
    /// with the reason.
    async fn not_rebooked(&self, buyer: &Buyer, change_id: &str, old_itinerary_id: &str, error: ApiError) -> ApiError {
        let message = &error.message;
        tracing::warn!(
            change_id,
            itinerary_id = old_itinerary_id,
            message,
            "a new stay was not booked; the old one is as it was"
        );
        if !buyer.is_test {
            let ending = Ending {
                status: Status::Failed,
                new_itinerary_id: None,
                refund: None,
                penalty: None,
                error: message,
            };
            self.end_change(change_id, &ending).await;
        }
        if let Some(recorder) = &buyer.recorder {
            recorder.set_kind(Kind::Change).await;
            let failed = json!({"change_id": change_id, "old_itinerary_id": old_itinerary_id, "error": message});
            recorder.note("booking_change_failed", fields(failed)).await;
        }
        error
            .with_detail("change_id", &change_id)
            .with_detail("change_status", &Status::Failed.as_str())
    }

    /// Keeps the booking from being changed twice, and leaves a trace if we break off.
    async fn begin_change(&self, buyer: &Buyer, basis: &Basis, change_id: &str) -> Result<(), ApiError> {
        let old = &basis.old.booking;
        let session_id = match &buyer.recorder {
            Some(recorder) => Some(recorder.id().await.to_string()),
            None => None,
        };
        let change = NewChange {
            change_id,
            client_id: buyer.client_id.as_deref(),
            old_itinerary_id: &old.itinerary_id,
            old_total: sold_total(old),
            old_currency: &old.currency,
            new_total: Some(round2(basis.new.total)),
            new_currency: &basis.new.currency,
            session_id: session_id.as_deref(),
        };
        let started = db::transaction(async |tx| booking_changes::start(tx, &change).await).await;
        if started.map_err(|error| failed("booking change could not be recorded", &error))? {
            return Ok(());
        }
        let message = format!(
            "itinerary {} already has a change in progress or done; it cannot be changed again",
            old.itinerary_id
        );
        Err(ApiError::conflict(message))
    }

    /// The bookings are what they are by now, so a row that cannot be written is no failure of the change.
    pub(crate) async fn end_change(&self, change_id: &str, ending: &Ending<'_>) {
        let ended = db::transaction(async |tx| booking_changes::finish(tx, change_id, ending).await).await;
        match ended {
            Ok(true) => {}
            Ok(false) => tracing::error!(change_id, ?ending, "a change was ended by somebody else"),
            Err(error) => tracing::error!(%error, change_id, ?ending, "what came of a change is not stored"),
        }
    }

    async fn book_new(self: &Arc<Self>, buyer: &Buyer, basis: &Basis, request: StayChange) -> Result<Booked, ApiError> {
        let old = &basis.old;
        let create = CreateRequest {
            hold_token: basis.token.clone(),
            guest: request.guest.unwrap_or_else(|| guest_of(old)),
            rooms: request.rooms,
            special_instructions: request
                .special_instructions
                .unwrap_or_else(|| old.booking.special_instructions.clone()),
            ..Default::default()
        };
        let error = match self.create(buyer, create).await {
            Ok(created) => {
                return Ok(Booked {
                    itinerary_id: created.booking.itinerary_id.clone(),
                    status: created.booking.status.clone(),
                    itinerary: Some(Itinerary {
                        booking: created.booking,
                        links: Default::default(),
                        test_guest: created.test_guest,
                    }),
                });
            }
            Err(error) => error,
        };
        // The supplier is being asked whether it has booked. Until it has said so this is no failure, and
        // the change waits for it like for a hotel.
        if error.code == Code::Conflict
            && let Ok(Some(usage)) = holds::usage(&basis.token, &buyer.tenant).await
            && let (Some(itinerary_id), None) = (usage.confirming, usage.consumed_at)
        {
            return Ok(Booked {
                itinerary_id,
                status: "BOOKING".to_owned(),
                itinerary: None,
            });
        }
        Err(error)
    }
}

/// Why this booking cannot be changed now: it is being replaced by another one, or it replaces one and the
/// hotel has not confirmed it. Until that has ended both stay as they are.
pub(crate) async fn changing(buyer: &Buyer, itinerary_id: &str) -> Result<Option<String>, ApiError> {
    if buyer.is_test {
        return Ok(None);
    }
    let unread = |error| failed("booking change lookup failed", &error);
    if let Some(change) = booking_changes::replacing(itinerary_id).await.map_err(unread)? {
        return Ok(Some(format!(
            "itinerary {itinerary_id} already has change {} ({}); it cannot be changed again",
            change.change_id, change.status
        )));
    }
    awaiting(buyer, itinerary_id).await
}

/// The same for the second reason alone.
async fn awaiting(buyer: &Buyer, itinerary_id: &str) -> Result<Option<String>, ApiError> {
    let change = booking_changes::awaiting(itinerary_id, buyer.client_id.as_deref()).await;
    let change = change.map_err(|error| failed("booking change lookup failed", &error))?;
    Ok(change.map(|change| {
        format!(
            "itinerary {itinerary_id} replaces {} in change {}, which awaits this booking's confirmation; it cannot be \
             changed until it is confirmed",
            change.old_itinerary_id, change.change_id
        )
    }))
}

/// Whether there is a booking that can be changed. An attempt is none.
pub(crate) fn is_standing(booking: &Booking) -> bool {
    ["CONFIRMED", "PENDING"].contains(&&*booking.status.to_uppercase())
}

/// Our operations settle it with the supplier and the client.
pub(crate) async fn leave_to_operations(booking_id: &str, change_id: &str, new_itinerary_id: &str, why: &str) {
    let why = format!(
        "change {change_id} booked the replacement {new_itinerary_id}; the original booking was not cancelled: {why}"
    );
    let opened =
        db::transaction(async |tx| incidents::open(tx, booking_id, Incident::ReplacedNotCancelled, Some(&why)).await);
    if let Err(error) = opened.await {
        tracing::error!(%error, booking_id, why, "our operations are not told about a booking that was not cancelled");
    }
}

/// The new stay may be at the supplier that now sells the hotel best, so the hotel counts and not the
/// property.
async fn is_same_hotel(old_property_id: &str, new: &NewStay) -> laravel::Result<bool> {
    let old = old_property_id.trim();
    if old.is_empty() {
        return Ok(false);
    }
    // What a test books is kept under our hotel.
    if old == new.property_id || old == new.hotel_id {
        return Ok(true);
    }
    let hotel_id = hotels::of_property(old).await?;
    Ok(hotel_id.is_some_and(|hotel_id| hotel_id == new.hotel_id))
}

/// Our rule: a change must not cost the client more than it has paid, and giving the old booking up must be
/// free.
fn refusals(old: &Booking, new_total: Option<f64>, cancellation: Option<&CancelTerms>) -> Vec<Refusal> {
    let (sold, currency) = (sold_total(old), &old.currency);
    let price = match new_total {
        None => Some(Refusal {
            code: "price_not_comparable",
            message: format!(
                "the new stay's price could not be converted to {currency} to compare it with what this booking was \
                 sold at"
            ),
        }),
        Some(total) if total > sold + PRICE_TOLERANCE => Some(Refusal {
            code: "price_above_sold",
            message: format!(
                "the new stay costs {total:.2} {currency}, above the {sold:.2} {currency} this booking was sold at"
            ),
        }),
        Some(_) => None,
    };
    let cancellation = match cancellation {
        None => Some(Refusal {
            code: "cancellation_unknown",
            message: "whether this booking can be cancelled free of charge now could not be determined".to_owned(),
        }),
        Some(terms) if !terms.is_free() => Some(Refusal {
            code: "cancellation_not_free",
            message: format!(
                "cancelling this booking now is not free of charge (penalty {:.2} {}), so it cannot be amended",
                terms.penalty, terms.currency
            ),
        }),
        Some(_) => None,
    };
    price.into_iter().chain(cancellation).collect()
}

/// What the client pays for what is left of the booking.
fn sold_total(booking: &Booking) -> f64 {
    active_total(booking).unwrap_or(booking.total)
}

/// What the client does not get back of a cancelled booking. A supplier can give back more than we charged.
fn kept_of(booking: &Booking, refund: f64) -> f64 {
    round2(sold_total(booking) - refund).max(0.0)
}

/// The rooms to cancel when the booking is given up. None means all of them: only a booking that has lost
/// a room is taken apart, so that its cancellation is about the others.
#[must_use]
pub fn rooms_left(booking: &Booking) -> Vec<i64> {
    if !booking.rooms.iter().any(is_cancelled) {
        return Vec::new();
    }
    let left = booking.rooms.iter().filter(|room| !is_cancelled(room));
    left.map(|room| room.room_index).collect()
}

fn guest_of(old: &Itinerary) -> Guest {
    let booking = &old.booking;
    old.test_guest.clone().unwrap_or_else(|| Guest {
        first_name: booking.guest_first_name.clone(),
        last_name: booking.guest_last_name.clone(),
        email: booking.guest_email.clone(),
        phone: booking.guest_phone.clone(),
        ..Default::default()
    })
}

/// What a client reads when the old booking is kept for now.
fn waits(new: &Booked, old: &str) -> String {
    let new_id = &new.itinerary_id;
    if new.status == "BOOKING" {
        return format!(
            "The new booking {new_id} is being confirmed with the supplier. The current booking {old} stays active and \
             is cancelled automatically once {new_id} is confirmed; if {new_id} is not booked, {old} is kept and the \
             change fails. Read this change again for the outcome."
        );
    }
    format!(
        "The new booking {new_id} is pending the hotel's confirmation. The current booking {old} stays active and is \
         cancelled automatically once {new_id} is confirmed; if {new_id} is not confirmed, {old} is kept and the change \
         fails."
    )
}

/// The fields of a note in the session log.
fn fields(object: Value) -> Map<String, Value> {
    match object {
        Value::Object(fields) => fields,
        _ => unreachable!("a note is written as an object"),
    }
}

impl ChangePreview {
    fn in_words(&self) -> String {
        let (new, currency) = (&self.new, &self.old.currency);
        let CancelTerms { refund, penalty, .. } = self.cancellation;
        let mut message = match (self.new_total, self.difference) {
            (Some(total), Some(difference)) => format!(
                "The new stay costs {total:.2} {currency}; cancelling the current booking refunds {refund:.2} \
                 {currency} (penalty {penalty:.2} {currency}). Net difference: {difference:.2} {currency}."
            ),
            _ => format!(
                "The new stay costs {:.2} {}; it could not be converted to {currency}, so the difference is not shown. \
                 Cancelling the current booking refunds {refund:.2} {currency}.",
                new.total, new.currency
            ),
        };
        if self.is_indicative && self.new_total.is_some() {
            message += &format!(
                " The supplier charges {:.2} {}; the converted figures are indicative.",
                new.total, new.currency
            );
        }
        message += " Accepting books the new stay first and cancels this booking only after the new one is confirmed; \
                    if the new booking is on request, this booking stays active until the hotel confirms it.";
        if let Some(refusal) = self.refusals.first().filter(|_| self.is_enforced) {
            message += &format!(" This change would be refused: {}.", refusal.message);
        }
        message
    }
}

impl NewStay {
    /// What a client knows the hotel by.
    #[must_use]
    pub fn shown_property(&self) -> &str {
        if self.hotel_id.is_empty() {
            &self.property_id
        } else {
            &self.hotel_id
        }
    }
}

impl From<Hold> for NewStay {
    fn from(hold: Hold) -> Self {
        Self {
            hotel_id: hold.hotel_id,
            property_id: hold.property_id,
            room_id: hold.room_id,
            checkin: hold.checkin,
            checkout: hold.checkout,
            adults: hold.party.adults,
            room_count: hold.party.room_count(),
            total: hold.total,
            currency: hold.currency,
            refundable: hold.refundable,
            confirmation: match hold.confirmation.as_str() {
                "on_request" => Confirmation::OnRequest,
                _ => Confirmation::Instant,
            },
            expires_at: hold.expires_at,
            rooms: hold.rooms,
        }
    }
}

impl From<TestHold> for NewStay {
    fn from(hold: TestHold) -> Self {
        Self {
            hotel_id: hold.hotel_id,
            property_id: hold.property_id,
            room_id: hold.room_id,
            checkin: hold.checkin,
            checkout: hold.checkout,
            adults: hold.adults,
            room_count: hold.rooms.len().max(1),
            total: hold.total,
            currency: hold.currency,
            refundable: hold.refundable,
            confirmation: hold.confirmation,
            expires_at: hold.expires_at,
            rooms: hold.rooms,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A total can have more places than the price a client sees.
    #[test]
    fn the_same_price_is_not_dearer() {
        let old = Booking {
            total: 99.996,
            ..Default::default()
        };
        let codes = |new_total| {
            let refusals = refusals(&old, new_total, None);
            refusals.iter().map(|refusal| refusal.code).collect::<Vec<_>>()
        };

        assert_eq!(codes(Some(100.0)), ["cancellation_unknown"]);
        assert_eq!(codes(Some(100.01)), ["price_above_sold", "cancellation_unknown"]);
        assert_eq!(codes(None), ["price_not_comparable", "cancellation_unknown"]);
    }

    #[test]
    fn a_room_that_was_cancelled_before_costs_nothing_again() {
        let room = |status: &str, refund_amount| BookingRoom {
            status: status.to_owned(),
            refund_amount,
            ..Default::default()
        };
        let old = Booking {
            total: 300.0,
            rooms: vec![room("CANCELLED", Some(100.0)), room("CONFIRMED", None)],
            ..Default::default()
        };

        assert_eq!(kept_of(&old, 150.0), 50.0);
        assert_eq!(kept_of(&old, 200.004), 0.0);
        assert_eq!(kept_of(&old, 250.0), 0.0);
    }
}
