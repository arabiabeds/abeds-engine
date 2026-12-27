//! Books a hold at its supplier.
//!
//! ```text
//! checked        guest, hold, dates, rooms, our cost        nothing has happened yet
//! credit         set aside                                  given back when the create ends
//! hold           claimed                                    given back when the next step fails
//! price          confirmed once more
//! attempt        written down                               from here on the hold is spent
//! supplier       told to book
//! outcome        booking, or failure, or unknown            each is written down
//! ```
//!
//! From the credit on it all runs [to the end](crate::to_the_end), even when the client hangs up.

use std::sync::Arc;
use std::time::Instant;

use abeds_db::bookings::{Booking, Ledger, Terms};
use abeds_db::creates::{
    self, Attempt, BookedTerms, Check, Completion, Failed, FollowUp, Lookup, Outcome, StoredReference,
};
use abeds_db::holds::{Claim, Hold};
use abeds_db::{bookings, holds, markup_rules};
use abeds_foundation::error::{ApiError, Code};
use abeds_foundation::json;
use abeds_search::request::check_checkin;
use abeds_sessionlog::{Relation, SessionId};
use abeds_supplier::{
    self as supplier, BookingRequest, Confirmation, ErrorKind, Reference, RevalidationRequest, Status, Supplier,
};
use laravel::db;
use serde_json::json;
use uuid::Uuid;

use crate::confirmed::Confirmed;
use crate::create::{Draft, booking_number, itinerary_id, log_booking, names};
use crate::failure::Failure;
use crate::guests::{self, RoomGuests};
use crate::ledger::in_books;
use crate::margin::{Cost, Sale};
use crate::price_change::{Charged, Prices};
use crate::retry::{LAST_LOOKUP, RUNNING_RETRY, SECOND_LOOKUP, pick_up_at};
use crate::rooms::at_booking;
use crate::stay::invalid;
use crate::{BookingService, Buyer, Created, credit, to_the_end};

/// A booking that only has to be made.
struct Order {
    hold: Hold,
    draft: Draft,
    itinerary_id: String,
    booking_id: String,
    property_name: String,
    room_name: String,
    sale: Ledger,
    cost: f64,
    cost_ledger: Ledger,
    /// How the cost was derived, as a document.
    pricing: String,
    session_id: Option<String>,
}

/// An attempt that is written down, with what the supplier needs to book it.
struct Begun {
    supplier: Arc<dyn Supplier>,
    confirmed: Confirmed,
    state: Vec<u8>,
    idempotency_key: String,
    follows_up: bool,
}

impl BookingService {
    pub(crate) async fn book_held(
        self: &Arc<Self>,
        buyer: &Buyer,
        draft: Draft,
        token: &str,
        started: Instant,
    ) -> Result<Created, ApiError> {
        if token.is_empty() {
            let message = "prebook_token (or its alias hold_token) is required";
            return Err(invalid("hold_token", message));
        }
        // A repeated create is answered before anything is reserved or claimed.
        let reference = draft.client_reference.as_deref();
        if let Some(created) = self.made_under(buyer, reference, started).await? {
            return Ok(created);
        }
        if let Some(created) = self.made_of(buyer, token, started).await? {
            return Ok(created);
        }

        let order = self.order(buyer, draft, token).await?;
        let (service, buyer, token) = (Arc::clone(self), buyer.clone(), token.to_owned());
        to_the_end(async move { service.place(&buyer, &order, &token, started).await }).await
    }

    async fn order(&self, buyer: &Buyer, draft: Draft, token: &str) -> Result<Order, ApiError> {
        let hold = holds::find(token, &buyer.tenant).await.map_err(Failure::from)?;
        let mut hold = hold.ok_or(Failure::OfferUnavailable)?;
        self.check_access(buyer, &hold.supplier_code)?;
        if let Some(recorder) = &buyer.recorder
            && let Some(session) = hold.session_id.as_deref().and_then(SessionId::parse)
        {
            recorder.resolve(&session).await;
        }
        check_checkin(hold.checkin, (self.clock)())?;
        guests::fit(&draft.rooms, &hold.rooms, hold.party.room_count())?;

        let rates = &self.search.setup().fx;
        let in_books = |amount| in_books(amount, &hold.currency, rates);
        let sale = in_books(hold.total)?;
        let rules = markup_rules::enabled().await.map_err(Failure::from)?;
        let sold = Sale {
            supplier_code: &hold.supplier_code,
            client_id: buyer.client_id.as_deref().unwrap_or_default(),
            property_id: &hold.property_id,
            room_id: &hold.room_id,
            currency: &hold.currency,
            price: hold.total,
        };
        let cost = Cost::of(&sold, &rules).map_err(|error| {
            tracing::error!(%error, supplier = hold.supplier_code, property_id = hold.property_id, "a booking has no cost");
            let message = "cannot determine the supplier cost of this booking; check the server logs for details";
            ApiError::new(Code::Internal, message)
        })?;
        let cost_ledger = in_books(cost.amount)?;
        let (property_name, room_name) = names(&hold.property_id, &hold.room_id, &mut hold.rooms).await;
        Ok(Order {
            itinerary_id: itinerary_id(),
            booking_id: format!("ABD-BKG-{}", booking_number()),
            property_name,
            room_name,
            sale,
            cost: cost.amount,
            cost_ledger,
            pricing: document(&cost),
            session_id: match &buyer.recorder {
                Some(recorder) => Some(recorder.id().await.to_string()),
                None => None,
            },
            hold,
            draft,
        })
    }

    async fn place(&self, buyer: &Buyer, order: &Order, token: &str, started: Instant) -> Result<Created, ApiError> {
        let reservation = credit::reserve(buyer, order.sale.usd).await?;
        let booked = self.book(buyer, order, reservation).await;
        // As long as the supplier may have booked, the credit is not free.
        let may_be_booked = matches!(booked, Err(Failure::Ambiguous | Failure::Unknown));
        if let Some(reservation) = reservation.filter(|_| !may_be_booked) {
            credit::give_back(reservation).await;
        }
        let failure = match booked {
            Ok(booking) => return Ok(Created::new(booking, started)),
            Err(failure) => failure,
        };
        if failure == Failure::Unknown {
            let error = ApiError::from(failure);
            // An operator can watch the attempt in the portal. A client only asks again.
            return Err(match buyer.client_id {
                Some(_) => error,
                None => error
                    .with_detail("itinerary_id", &order.itinerary_id)
                    .with_detail("confirming", &true),
            });
        }
        self.made_meanwhile(buyer, order, token, &failure, started)
            .await
            .unwrap_or_else(|| Err(failure.into()))
    }

    /// What another create of the same client made while this one was on its way. `None` when this one
    /// failed for a reason of its own.
    async fn made_meanwhile(
        &self,
        buyer: &Buyer,
        order: &Order,
        token: &str,
        failure: &Failure,
        started: Instant,
    ) -> Option<Result<Created, ApiError>> {
        let reference = order.draft.client_reference.as_deref();
        match self.made_under(buyer, reference, started).await {
            Ok(None) => {}
            Ok(Some(created)) => return Some(Ok(created)),
            Err(error) if error.code == Code::Conflict => return Some(Err(error)),
            Err(_) => {}
        }
        if !matches!(failure, Failure::Running { .. }) {
            return None;
        }
        self.made_of(buyer, token, started).await.transpose()
    }

    async fn book(&self, buyer: &Buyer, order: &Order, reservation: Option<i64>) -> Result<Booking, Failure> {
        let id = order.hold.id;
        match db::transaction(async |tx| holds::claim(tx, id).await).await? {
            Claim::Taken => {}
            Claim::Expired => return Err(Failure::OfferUnavailable),
            Claim::Occupied => return Err(running()),
        }
        let begun = match self.begin(buyer, order, reservation).await {
            Ok(begun) => begun,
            Err(failure) => {
                if let Err(error) = db::transaction(async |tx| holds::release(tx, id).await).await {
                    tracing::error!(%error, hold = id, "a hold was not given back; nobody can book it any more");
                }
                return Err(failure);
            }
        };
        self.send(buyer, order, begun).await
    }

    /// Confirms the price once more and writes the attempt down. Nothing is booked when this fails.
    async fn begin(&self, buyer: &Buyer, order: &Order, reservation: Option<i64>) -> Result<Begun, Failure> {
        let Order { hold, draft, .. } = order;
        // Both can have changed since the hold was read.
        self.check_access(buyer, &hold.supplier_code)?;
        let setup = self.search.setup();
        let supplier = setup
            .connections
            .for_sale(hold.organization_id, &hold.supplier_code, hold.account_id)
            .ok_or(Failure::Unavailable)?;

        let quote = self.confirm_held(&**supplier, hold).await?;
        // The client accepted a refundable rate, or one that is not. Either way it gets what it accepted.
        if quote.refundable != hold.refundable || quote.currency != hold.currency {
            return Err(Failure::OfferChanged);
        }
        // The client pays the price of the hold. We book as long as we do not lose money by it.
        let most = order.most();
        if quote.total_amount > most {
            tracing::warn!(
                supplier = hold.supplier_code,
                sale = hold.total,
                most,
                now = quote.total_amount,
                "a price rose above what the client pays; not booked"
            );
            return Err(Failure::OfferChanged);
        }
        if quote.state.is_empty() || quote.total_amount < 0.0 {
            return Err(Failure::Rejected);
        }
        let state = quote.state.clone();
        // A booking takes the confirmation from the supplier's answer to the create.
        let confirmation = quote.confirmation.unwrap_or(Confirmation::Instant);
        let confirmed = Confirmed::new(quote, confirmation, &**supplier, &setup.tax_labels);

        let rooms = order.rooms(&confirmed, "");
        let idempotency_key = Uuid::new_v4().to_string();
        let follows_up = supplier.follows_up_unknown_creates();
        let attempt = Attempt {
            hold_id: hold.id,
            booking_id: &order.booking_id,
            itinerary_id: &order.itinerary_id,
            client_id: buyer.client_id.as_deref(),
            client_reference: draft.client_reference.as_deref(),
            property_name: &order.property_name,
            room_name: &order.room_name,
            adults: hold.party.adults,
            room_count: rooms.len().max(hold.party.room_count()),
            rooms: &rooms,
            guest_first_name: &draft.guest.first_name,
            guest_last_name: &draft.guest.last_name,
            guest_email: &draft.guest.email,
            guest_phone: &draft.guest.phone,
            special_instructions: &draft.special_instructions,
            session_id: order.session_id.as_deref(),
            sale: order.sale,
            cost: order.cost,
            cost_ledger: order.cost_ledger,
            pricing: &order.pricing,
            idempotency_key: &idempotency_key,
            follow_up: follows_up.then(|| FollowUp {
                pick_up_at: pick_up_at((self.clock)()),
                credit_reservation: reservation,
            }),
        };
        match db::transaction(async |tx| creates::begin(tx, &attempt).await).await? {
            creates::Begun::Written => {}
            creates::Begun::HoldGone => return Err(Failure::OfferUnavailable),
            creates::Begun::ReferenceTaken => return Err(running()),
        }
        Ok(Begun {
            supplier: Arc::clone(supplier),
            confirmed,
            state,
            idempotency_key,
            follows_up,
        })
    }

    async fn confirm_held(&self, supplier: &dyn Supplier, hold: &Hold) -> Result<supplier::Quote, Failure> {
        let state = self.sealer.open(&hold.sealed_state).map_err(|error| {
            tracing::error!(%error, hold = hold.id, "the sealed state of a hold cannot be read");
            Failure::Rejected
        })?;
        let request = RevalidationRequest {
            property_id: hold.property_id.clone(),
            room_id: hold.room_id.clone(),
            rate_id: hold.rate_id.clone(),
            checkin: hold.checkin.to_string(),
            checkout: hold.checkout.to_string(),
            occupancy: hold.party.adults,
            currency: hold.currency.clone(),
        };
        // Several offers have one state together, and only what made it can read it.
        let is_combined = hold.rooms.windows(2).any(|pair| pair[0].rate_id != pair[1].rate_id);
        Ok(if is_combined {
            let supplier = supplier.multi_room().ok_or(Failure::Unavailable)?;
            supplier.revalidate_selection(&[&state], &request).await?
        } else {
            supplier.revalidate(&state, &request).await?
        })
    }

    /// Tells the supplier to book and writes down what comes of it.
    async fn send(&self, buyer: &Buyer, order: &Order, begun: Begun) -> Result<Booking, Failure> {
        let Order { hold, draft, .. } = order;
        let request = BookingRequest {
            guest: (&draft.guest).into(),
            special_instructions: draft.special_instructions.clone(),
            idempotency_key: begun.idempotency_key.clone(),
            rooms: draft.rooms.iter().map(supplier::RoomGuests::from).collect(),
        };
        let answer = begun.supplier.create(&begun.state, &request).await;
        let (booking, status) = match answer {
            Ok(booking) => match (&booking.reference.id, stored_status(booking.status)) {
                (Some(_), Some(status)) => (booking, status),
                // It is no failure, but nothing that we could store as a booking either.
                (id, _) => {
                    let detail = format!(
                        "create answered reference {:?} with status {:?}",
                        id.as_deref().unwrap_or_default(),
                        booking.status.as_str()
                    );
                    let error = supplier::Error::ambiguous(detail);
                    return Err(self.not_booked(buyer, order, &begun, error, &booking.reference).await);
                }
            },
            Err(failure) => {
                let supplier::CreateFailure { error, reference, .. } = *failure;
                return Err(self.not_booked(buyer, order, &begun, error, &reference).await);
            }
        };

        let charged = Charged::of(&order.prices(), begun.confirmed.total, booking.price.as_ref());
        let bed = booking.bed.as_ref().map_or("", |bed| bed.description.as_str());
        let rooms = order.rooms(&begun.confirmed, bed);
        let terms = begun.terms();
        let hotel_confirmation_number = booking.hotel_confirmation_number.as_deref().unwrap_or_default();
        let completion = Completion {
            hold_id: hold.id,
            booking_id: &order.booking_id,
            supplier_code: &hold.supplier_code,
            idempotency_key: &begun.idempotency_key,
            status,
            reference: self.stored_reference(&booking.reference),
            hotel_confirmation_number: hotel_confirmation_number.trim(),
            rooms: &rooms,
            booked: BookedTerms {
                terms: &terms,
                board: order.board(),
                supplier_amount: charged.amount,
                price_change: &document(&charged.change),
            },
            dispute: charged.dispute.clone(),
        };
        let stored = match self.complete(buyer, order, &completion).await {
            Ok(stored) => stored,
            Err(failure) => {
                // The client is told that there is no booking, so there must not be one: our operations
                // get an incident and settle it with the supplier.
                let id = booking.reference.id.as_deref().unwrap_or_default();
                let reason = format!("the supplier booked {id} but recording the booking failed");
                let check = Check::Done {
                    outcome: Outcome::Exists,
                    supplier_status: status.to_owned(),
                    was_asked: false,
                };
                self.fail(order, &begun, &reason, &booking.reference, check).await;
                return Err(failure);
            }
        };
        if let Some(dispute) = &charged.dispute {
            let reference = booking.reference.id.as_deref();
            self.price_dispute_opened(
                &order.itinerary_id,
                &order.booking_id,
                &hold.supplier_code,
                reference,
                dispute,
            );
        }
        if let Some(recorder) = &buyer.recorder {
            log_booking(recorder, &stored, Some(&hold.supplier_code)).await;
            let meta = json!({
                "itinerary_id": order.itinerary_id,
                "booking_id": order.booking_id,
                "status": status,
            });
            recorder.note("booking_created", object(meta)).await;
        }
        Ok(stored)
    }

    /// Stores the booking together with the event about it, and reads it back as it is stored.
    async fn complete(&self, buyer: &Buyer, order: &Order, completion: &Completion<'_>) -> Result<Booking, Failure> {
        let stored = db::transaction(async |tx| {
            if !creates::complete(tx, completion).await? {
                return Err(laravel::Error::msg("the attempt is not under way any more"));
            }
            let booking = bookings::find(&order.itinerary_id, buyer.client_id.as_deref()).await?;
            let booking = booking.ok_or_else(|| laravel::Error::msg("the booking is not there"))?;
            self.tell(tx, "booking.created", &booking).await?;
            Ok(booking)
        });
        Ok(stored.await?)
    }

    /// Writes a create down that did not book, and says what the client is told.
    async fn not_booked(
        &self,
        buyer: &Buyer,
        order: &Order,
        begun: &Begun,
        error: supplier::Error,
        reference: &Reference,
    ) -> Failure {
        let is_ambiguous = error.kind() == ErrorKind::Ambiguous;
        let can_ask = reference.id.is_some() || !reference.state.is_empty();
        if is_ambiguous && begun.follows_up && can_ask && self.await_outcome(buyer, order, begun, reference).await {
            tracing::warn!(%error, booking_id = order.booking_id, "the outcome of a create is unknown; it is looked up");
            return Failure::Unknown;
        }
        let check = if !is_ambiguous && reference.id.is_none() {
            Check::NotNeeded
        } else if can_ask {
            check(begun.supplier.retrieve(reference).await)
        } else {
            // Nothing the supplier could be asked by. A person can still ask with our key.
            Check::Done {
                outcome: Outcome::Unknown,
                supplier_status: String::new(),
                was_asked: false,
            }
        };
        self.fail(order, begun, &error.to_string(), reference, check).await;
        error.into()
    }

    /// `false` when the attempt cannot be left open; it then counts as failed.
    async fn await_outcome(&self, buyer: &Buyer, order: &Order, begun: &Begun, reference: &Reference) -> bool {
        let now = (self.clock)();
        let next_look_at = now + SECOND_LOOKUP;
        let lookup = Lookup {
            unknown_since: Some(now),
            next_look_at: Some(next_look_at),
        };
        let terms = begun.terms();
        let booked = BookedTerms {
            terms: &terms,
            board: order.board(),
            supplier_amount: begun.confirmed.total,
            price_change: &document(&Charged::of(&order.prices(), begun.confirmed.total, None).change),
        };
        let stored = self.stored_reference(reference);
        let marked =
            db::transaction(async |tx| creates::await_outcome(tx, &order.booking_id, lookup, &stored, &booked).await);
        match marked.await {
            Ok(true) => {}
            Ok(false) => return false,
            Err(error) => {
                tracing::error!(%error, booking_id = order.booking_id, "an attempt could not be left open");
                return false;
            }
        }
        if let Some(recorder) = &buyer.recorder {
            let meta = json!({
                "booking_id": order.booking_id,
                "retrieve_2_at": json::rfc3339(next_look_at),
                "retrieve_3_at": json::rfc3339(now + LAST_LOOKUP),
            });
            recorder.note("create.outcome_unknown", object(meta)).await;
            recorder.link(&order.itinerary_id, Relation::Created).await;
        }
        true
    }

    /// An attempt that cannot even be written down as failed stays open; whoever cleans up after crashes
    /// finds it.
    async fn fail(&self, order: &Order, begun: &Begun, reason: &str, reference: &Reference, check: Check) {
        let failed = Failed {
            hold_id: Some(order.hold.id),
            booking_id: &order.booking_id,
            supplier_code: &order.hold.supplier_code,
            idempotency_key: Some(&begun.idempotency_key),
            reason,
            reference: self.stored_reference(reference),
            check,
        };
        let (booking_id, supplier) = (&order.booking_id, &order.hold.supplier_code);
        if let Check::Done {
            outcome: outcome @ (Outcome::Exists | Outcome::Unknown),
            ..
        } = &failed.check
        {
            let outcome = outcome.as_str();
            tracing::warn!(
                booking_id,
                supplier,
                outcome,
                "a failed create can have booked; an incident is open"
            );
        }
        if let Err(error) = db::transaction(async |tx| creates::fail(tx, &failed).await).await {
            tracing::error!(%error, booking_id, supplier, reason, "a failed create was not written down");
        }
    }

    pub(crate) fn stored_reference<'a>(&self, reference: &'a Reference) -> StoredReference<'a> {
        StoredReference {
            id: reference.id.as_deref(),
            lookup_key: reference.lookup_key.as_deref(),
            sealed_state: (!reference.state.is_empty()).then(|| self.sealer.seal(&reference.state)),
        }
    }
}

impl Order {
    /// The most the supplier may charge. A price below that of the hold is always booked.
    fn most(&self) -> f64 {
        self.draft.most.unwrap_or_default().max(self.hold.total)
    }

    fn prices(&self) -> Prices<'_> {
        Prices {
            most: self.most(),
            ..Prices::of(&self.hold)
        }
    }

    /// The rooms as they are booked: the held ones with the terms of now. `bed` is the one the supplier
    /// booked, if it says so.
    fn rooms(&self, confirmed: &Confirmed, bed: &str) -> Vec<abeds_db::booking_room::BookingRoom> {
        let mut rooms = at_booking(&self.hold.rooms, confirmed);
        let named: &[RoomGuests] = &self.draft.rooms;
        guests::name(&mut rooms, named);
        if !bed.is_empty() {
            for room in &mut rooms {
                bed.clone_into(&mut room.bed_type);
            }
        }
        rooms
    }

    fn board(&self) -> &str {
        self.hold.rooms.first().map_or("", |room| &room.board_type)
    }
}

impl Begun {
    fn terms(&self) -> Terms {
        Terms {
            tax_lines: self.confirmed.tax_lines.clone(),
            remarks: self.confirmed.remarks.clone(),
            terms_links: crate::quote::terms_links(&*self.supplier, ""),
        }
    }
}

fn running() -> Failure {
    Failure::Running {
        retry_after: RUNNING_RETRY,
    }
}

/// How we store what the supplier accepted. `None` for a status that is no booking.
fn stored_status(status: Status) -> Option<&'static str> {
    match status {
        Status::Confirmed => Some("CONFIRMED"),
        Status::Pending | Status::OnRequest | Status::PendingPayment => Some("PENDING"),
        _ => None,
    }
}

/// What the supplier's own view says about a create that failed.
fn check(answer: supplier::Result<Option<supplier::Snapshot>>) -> Check {
    let was_asked = true;
    let snapshot = match answer {
        Ok(snapshot) => snapshot,
        Err(error) => {
            tracing::error!(%error, "a supplier could not say whether it has a booking; it is asked again");
            return Check::Pending { was_asked };
        }
    };
    let (outcome, supplier_status) = judge(snapshot.as_ref());
    Check::Done {
        outcome,
        supplier_status,
        was_asked,
    }
}

/// What the supplier has, and its word for it.
pub(crate) fn judge(snapshot: Option<&supplier::Snapshot>) -> (Outcome, String) {
    let Some(snapshot) = snapshot else {
        return (Outcome::Absent, String::new());
    };
    let outcome = match snapshot.status {
        Status::Rejected | Status::Failed | Status::Cancelled => Outcome::Dead,
        // A word we do not know counts as a booking: somebody has to look at it.
        _ => Outcome::Exists,
    };
    let word = match &*snapshot.supplier_status {
        "" => snapshot.status.as_str(),
        word => word,
    };
    (outcome, word.to_owned())
}

pub(crate) fn document(value: &impl serde::Serialize) -> String {
    let document = json::to_raw(value).expect("our own documents can be written");
    document.get().to_owned()
}

pub(crate) fn object(value: serde_json::Value) -> abeds_sessionlog::Meta {
    match value {
        serde_json::Value::Object(object) => object,
        other => unreachable!("{other} is no object"),
    }
}
