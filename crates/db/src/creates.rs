//! The create of a booking in `own_portal.bookings` and the first of its `booking_lines`: from the attempt
//! to the booking.
//!
//! ```text
//! begin -> BOOKING -> complete      -> CONFIRMED or PENDING
//!                  -> fail          -> FAILED, for good
//!                  -> await_outcome -> still BOOKING, while the supplier is asked whether it booked
//! ```
//!
//! The attempt is written before the supplier is called. Whatever happens then, a crash included, there
//! is a row that says that something was sent. BOOKING and FAILED are never shown to a client and never
//! count against its credit.
//!
//! A FAILED row stays one even if the supplier turns out to have the booking, because the client was
//! told that there is none. An incident then asks our operations to settle it at the supplier.

use abeds_foundation::json;
use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, Transaction};

use crate::Money;
use crate::attempts::{self, CreateAttempt};
use crate::booking_room::BookingRoom;
use crate::bookings::{Ledger, Terms};
use crate::holds::STATE_KEY_VERSION;
use crate::incidents::{self, Incident};

/// What a booking has besides its hold. The stay, the price and the supplier are read from the hold
/// itself, so a booking cannot differ from what was quoted.
#[derive(Clone, Debug)]
pub struct Attempt<'a> {
    pub hold_id: i64,
    pub booking_id: &'a str,
    pub itinerary_id: &'a str,
    pub client_id: Option<&'a str>,
    /// The client's own name for the booking. Two live bookings of a client cannot share one.
    pub client_reference: Option<&'a str>,
    pub property_name: &'a str,
    pub room_name: &'a str,
    pub adults: u32,
    pub rooms: &'a [BookingRoom],
    pub room_count: usize,
    pub guest_first_name: &'a str,
    pub guest_last_name: &'a str,
    pub guest_email: &'a str,
    pub guest_phone: &'a str,
    pub special_instructions: &'a str,
    pub session_id: Option<&'a str>,
    pub sale: Ledger,
    /// What we expect to pay the supplier, in the currency of the hold, and how that was derived.
    pub cost: f64,
    pub cost_ledger: Ledger,
    pub pricing: &'a str,
    /// What the supplier knows the booking by.
    pub idempotency_key: &'a str,
    pub follow_up: Option<FollowUp>,
}

/// For a create whose unknown outcome is looked up later instead of counting as a failure.
#[derive(Clone, Copy, Debug)]
pub struct FollowUp {
    /// When the lookup starts even if the create never came back, because the process stopped.
    pub pick_up_at: Timestamp,
    /// Stays reserved until the outcome is known.
    pub credit_reservation: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Begun {
    Written,
    HoldGone,
    /// Another live booking of the client has the reference.
    ReferenceTaken,
}

/// How a booking is found again at the supplier, as it is stored.
#[derive(Clone, Debug, Default)]
pub struct StoredReference<'a> {
    pub id: Option<&'a str>,
    pub lookup_key: Option<&'a str>,
    /// `None` when the supplier never answered.
    pub sealed_state: Option<Vec<u8>>,
}

/// What the supplier's answer adds to the attempt.
#[derive(Clone, Debug)]
pub struct Completion<'a> {
    pub hold_id: i64,
    pub booking_id: &'a str,
    pub supplier_code: &'a str,
    pub idempotency_key: &'a str,
    /// `CONFIRMED` or `PENDING`.
    pub status: &'a str,
    pub reference: StoredReference<'a>,
    pub hotel_confirmation_number: &'a str,
    pub rooms: &'a [BookingRoom],
    pub booked: BookedTerms<'a>,
    pub dispute: Option<Dispute>,
}

/// The terms at the moment of booking.
#[derive(Clone, Debug)]
pub struct BookedTerms<'a> {
    pub terms: &'a Terms,
    pub board: &'a str,
    /// What the supplier charges us.
    pub supplier_amount: f64,
    /// How the price went from the search to the booking.
    pub price_change: &'a str,
}

/// The supplier booked at a higher price than it had confirmed. Our operations take it up with it.
#[derive(Clone, Debug, PartialEq)]
pub struct Dispute {
    pub expected: f64,
    pub booked: f64,
    pub currency: String,
    pub notes: String,
}

/// Why there is no booking, and what is known about it at the supplier.
#[derive(Clone, Debug)]
pub struct Failed<'a> {
    pub hold_id: Option<i64>,
    pub booking_id: &'a str,
    pub supplier_code: &'a str,
    pub idempotency_key: Option<&'a str>,
    /// For our operations. It names no supplier text that is not ours to store.
    pub reason: &'a str,
    pub reference: StoredReference<'a>,
    pub check: Check,
}

/// Whether the supplier has the booking all the same.
#[derive(Clone, Debug, PartialEq)]
pub enum Check {
    /// Nothing was sent that could have booked.
    NotNeeded,
    /// It has to be asked, now or again. `was_asked` when an attempt to ask has just failed.
    Pending { was_asked: bool },
    Done {
        outcome: Outcome,
        supplier_status: String,
        was_asked: bool,
    },
    /// It was asked for as long as the client could wait. Our operations hear of it now, and it is asked
    /// again for them.
    StillUnknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Absent,
    /// It has a booking that is not one any more.
    Dead,
    Exists,
    Unknown,
}

impl Outcome {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Absent => "absent",
            Self::Dead => "dead",
            Self::Exists => "exists",
            Self::Unknown => "unknown",
        }
    }

    /// The incident our operations get. Nothing is ever cancelled at the supplier by itself.
    pub(crate) fn incident(self) -> Option<Incident> {
        match self {
            Self::Exists => Some(Incident::ExistsAtSupplier),
            Self::Unknown => Some(Incident::OutcomeUnknown),
            Self::Absent | Self::Dead => None,
        }
    }
}

/// When the outcome of an attempt became unknown, and when it is looked up next.
#[derive(Clone, Copy, Debug, PartialEq, db::FromRow)]
pub struct Lookup {
    pub unknown_since: Option<Timestamp>,
    pub next_look_at: Option<Timestamp>,
}

/// `None` when the attempt is not one whose outcome is looked up.
pub async fn lookup_of(booking_id: &str) -> Result<Option<Lookup>> {
    db::query!(
        "SELECT create_unknown_at AS unknown_since, supplier_check_next_at AS next_look_at
         FROM own_portal.bookings
         WHERE booking_id = {booking_id} AND status = 'BOOKING' AND supplier_check = 'confirming'"
    )
    .select_one_as()
    .await
}

/// Writes the attempt. The hold must be claimed. Commit before the supplier is called.
pub async fn begin(tx: &mut Transaction<'_>, attempt: &Attempt<'_>) -> Result<Begun> {
    let Attempt {
        hold_id,
        booking_id,
        itinerary_id,
        client_id,
        client_reference,
        property_name,
        room_name,
        guest_first_name,
        guest_last_name,
        guest_email,
        guest_phone,
        special_instructions,
        session_id,
        pricing,
        idempotency_key,
        ..
    } = *attempt;
    let adults = i64::from(attempt.adults);
    let room_count = attempt.room_count as i64;
    let rooms = rooms_document(attempt.rooms)?;
    let check = attempt.follow_up.map(|_| "confirming");
    let pick_up_at = attempt.follow_up.map(|follow_up| follow_up.pick_up_at);
    let reservation = attempt.follow_up.and_then(|follow_up| follow_up.credit_reservation);
    let [sar, usd, eur, to_sar, to_usd, to_eur] = amounts(&attempt.sale);
    let written = db::query!(
        tx,
        "INSERT INTO own_portal.bookings (
             booking_id, itinerary_id, client_id, client_reference, property_id, property_name, room_id,
             room_name, rate_plan_id, checkin_date, checkout_date, occupancy, room_count, rooms, status,
             total_amount, currency, refundable, customer_first_name, customer_last_name, customer_email,
             customer_phone, special_instructions, hcn, sale_sar, sale_usd, sale_eur, sale_to_sar_rate,
             sale_to_usd_rate, sale_to_eur_rate, supplier_id, supplier_code, request_session_id,
             create_hold_id, create_idempotency_key, supplier_check, supplier_check_next_at,
             create_credit_reservation_id)
         SELECT {booking_id}, {itinerary_id}, {client_id}, {client_reference}, property_id, {property_name},
             room_id, {room_name}, rate_id, checkin_date, checkout_date, {adults}, {room_count},
             {rooms}::text::jsonb, 'BOOKING', total_amount, currency, refundable, {guest_first_name},
             {guest_last_name}, {guest_email}, {guest_phone}, {special_instructions}, '', {sar}, {usd}, {eur},
             {to_sar}, {to_usd}, {to_eur}, supplier_id, supplier_code, {session_id}, id, {idempotency_key},
             {check}, {pick_up_at}, {reservation}
         FROM own_portal.live_offer_holds
         WHERE id = {hold_id} AND claimed_at IS NOT NULL AND consumed_at IS NULL
           AND expires_at > now()
         ON CONFLICT DO NOTHING"
    )
    .update()
    .await?;
    if written == 0 {
        let is_taken = db::query!(
            tx,
            "SELECT EXISTS (SELECT 1 FROM own_portal.bookings
                            WHERE client_id = {client_id} AND client_reference = {client_reference})"
        )
        .scalar::<bool>()
        .await?;
        return Ok(match is_taken {
            Some(true) => Begun::ReferenceTaken,
            _ => Begun::HoldGone,
        });
    }

    let cost = Money(attempt.cost);
    let [sar, usd, eur, to_sar, to_usd, to_eur] = amounts(&attempt.cost_ledger);
    db::query!(
        tx,
        "INSERT INTO own_portal.booking_lines (
             booking_id, line_number, supplier_id, supplier_code, supplier_account_id, status, is_active,
             rebook_type, room_id, room_name, rate_plan_id, room_count, cost, cost_currency, cost_sar, cost_usd,
             cost_eur, cost_to_sar_rate, cost_to_usd_rate, cost_to_eur_rate, pricing)
         SELECT {booking_id}, 1, supplier_id, supplier_code, supplier_account_id, 'BOOKING', FALSE, 'initial',
             nullif(room_id, ''), nullif({room_name}, ''), nullif(rate_id, ''), {room_count}, {cost}, currency,
             {sar}, {usd}, {eur}, {to_sar}, {to_usd}, {to_eur}, {pricing}::text::jsonb
         FROM own_portal.live_offer_holds WHERE id = {hold_id}"
    )
    .update()
    .await?;
    Ok(Begun::Written)
}

/// Turns the attempt into the booking and spends the hold. `false` when the attempt is not under way
/// any more; the caller then rolls back.
pub async fn complete(tx: &mut Transaction<'_>, completion: &Completion<'_>) -> Result<bool> {
    let Completion {
        hold_id,
        booking_id,
        supplier_code,
        idempotency_key,
        status,
        hotel_confirmation_number,
        ..
    } = *completion;
    let rooms = rooms_document(completion.rooms)?;
    let terms = terms_document(completion.booked.terms)?;
    let updated = db::query!(
        tx,
        "UPDATE own_portal.bookings
         SET status = {status}, hcn = {hotel_confirmation_number}, rooms = {rooms}::text::jsonb,
             rate_terms = {terms}::text::jsonb,
             supplier_check_next_at = CASE WHEN supplier_check = 'confirming' THEN NULL
                                           ELSE supplier_check_next_at END,
             supplier_check = nullif(supplier_check, 'confirming'), updated_at = now()
         WHERE booking_id = {booking_id} AND status = 'BOOKING'"
    )
    .update()
    .await?;
    let consumed = db::query!(
        tx,
        "UPDATE own_portal.live_offer_holds SET consumed_at = now()
         WHERE id = {hold_id} AND claimed_at IS NOT NULL AND consumed_at IS NULL"
    )
    .update()
    .await?;
    if (updated, consumed) != (1, 1) {
        return Ok(false);
    }

    write_reference(tx, booking_id, &completion.reference).await?;
    write_terms(tx, booking_id, &completion.booked).await?;
    db::query!(
        tx,
        "UPDATE own_portal.booking_lines
         SET status = {status}, is_active = TRUE, hcn = nullif({hotel_confirmation_number}, '')
         WHERE booking_id = {booking_id} AND line_number = 1"
    )
    .update()
    .await?;
    if let Some(dispute) = &completion.dispute {
        open_dispute(tx, booking_id, dispute).await?;
    }
    let attempt = CreateAttempt {
        hold_id: Some(hold_id),
        booking_id,
        supplier_code,
        operation: "create",
        status: "success",
        reference: completion.reference.id,
        idempotency_key: Some(idempotency_key),
    };
    attempts::record(tx, &attempt).await?;
    Ok(true)
}

/// Ends the attempt without a booking and spends the hold. The client reference is free again, so the
/// client can book under it once more. An attempt that is not under way is left as it is.
pub async fn fail(tx: &mut Transaction<'_>, failed: &Failed<'_>) -> Result<()> {
    let Failed {
        hold_id,
        booking_id,
        supplier_code,
        idempotency_key,
        ..
    } = *failed;
    let reason = clipped(failed.reason, 2000);
    let (check, outcome, supplier_status, was_asked) = match &failed.check {
        Check::NotNeeded => (None, None, "", false),
        Check::Pending { was_asked } => (Some("pending"), None, "", *was_asked),
        Check::Done {
            outcome,
            supplier_status,
            was_asked,
        } => (Some("done"), Some(*outcome), clipped(supplier_status, 64), *was_asked),
        Check::StillUnknown => (Some("pending"), Some(Outcome::Unknown), "", false),
    };
    let is_pending = check == Some("pending");
    let outcome_word = outcome.map(Outcome::as_str);
    let lookup_key = failed.reference.lookup_key;
    let updated = db::query!(
        tx,
        "UPDATE own_portal.bookings
         SET status = 'FAILED', failure_reason = nullif({reason}, ''), failed_at = now(),
             attempted_client_reference = client_reference, client_reference = NULL,
             supplier_lookup_key = coalesce({lookup_key}, supplier_lookup_key), supplier_check = {check},
             supplier_check_next_at = CASE WHEN {is_pending} THEN now() END,
             supplier_outcome = {outcome_word}, supplier_outcome_status = nullif({supplier_status}, ''),
             updated_at = now()
         WHERE booking_id = {booking_id} AND status = 'BOOKING'"
    )
    .update()
    .await?;
    if updated == 0 {
        tracing::error!(booking_id, "an attempt that failed is not under way any more");
        return Ok(());
    }
    write_reference(tx, booking_id, &failed.reference).await?;
    db::query!(
        tx,
        "UPDATE own_portal.booking_lines
         SET status = 'FAILED', is_active = FALSE, updated_at = now()
         WHERE booking_id = {booking_id} AND status = 'BOOKING'"
    )
    .update()
    .await?;

    let mut attempt = CreateAttempt {
        hold_id,
        booking_id,
        supplier_code,
        operation: "create",
        status: "failed",
        reference: failed.reference.id,
        idempotency_key,
    };
    attempts::record(tx, &attempt).await?;
    if was_asked {
        attempt.operation = "retrieve";
        attempt.status = outcome_word
            .filter(|_| outcome != Some(Outcome::Unknown))
            .unwrap_or("failed");
        attempts::record(tx, &attempt).await?;
    }

    if let Some(incident) = outcome.and_then(Outcome::incident) {
        incidents::open(tx, booking_id, incident, None).await?;
    }
    Ok(())
}

/// Leaves the attempt open until the supplier says whether it booked. The terms are kept with it,
/// because nothing else remembers them by then. `false` when the attempt is not one that is looked up.
pub async fn await_outcome(
    tx: &mut Transaction<'_>,
    booking_id: &str,
    lookup: Lookup,
    reference: &StoredReference<'_>,
    booked: &BookedTerms<'_>,
) -> Result<bool> {
    let Lookup {
        unknown_since,
        next_look_at,
    } = lookup;
    let lookup_key = reference.lookup_key;
    let terms = terms_document(booked.terms)?;
    let updated = db::query!(
        tx,
        "UPDATE own_portal.bookings
         SET create_unknown_at = {unknown_since}, supplier_check_next_at = {next_look_at},
             supplier_check_attempts = 1, supplier_lookup_key = coalesce({lookup_key}, supplier_lookup_key),
             rate_terms = coalesce({terms}::text::jsonb, rate_terms), updated_at = now()
         WHERE booking_id = {booking_id} AND status = 'BOOKING' AND supplier_check = 'confirming'"
    )
    .update()
    .await?;
    if updated == 0 {
        return Ok(false);
    }
    write_reference(tx, booking_id, reference).await?;
    write_terms(tx, booking_id, booked).await?;
    Ok(true)
}

/// Call it when the line has the supplier's reference.
pub(crate) async fn open_dispute(tx: &mut Transaction<'_>, booking_id: &str, dispute: &Dispute) -> Result<()> {
    let Dispute { currency, notes, .. } = dispute;
    let (expected, booked) = (Money(dispute.expected), Money(dispute.booked));
    db::query!(
        tx,
        "INSERT INTO own_portal.price_disputes (
             itinerary_id, booking_id, booking_line_id, supplier_code, supplier_ref_id, expected_amount,
             booked_amount, currency, status, notes)
         SELECT b.itinerary_id, booking_id, l.id, l.supplier_code, l.supplier_ref_id, {expected}, {booked},
             {currency}, 'open', {notes}
         FROM own_portal.bookings b JOIN own_portal.booking_lines l USING (booking_id)
         WHERE booking_id = {booking_id} AND l.line_number = 1"
    )
    .update()
    .await?;
    Ok(())
}

/// What the supplier did not name stays as it was.
pub(crate) async fn write_reference(
    tx: &mut Transaction<'_>,
    booking_id: &str,
    reference: &StoredReference<'_>,
) -> Result<()> {
    let id = reference.id;
    let state = &reference.sealed_state;
    let version = state.as_ref().map(|_| STATE_KEY_VERSION);
    db::query!(
        tx,
        "UPDATE own_portal.booking_lines
         SET supplier_ref_id = coalesce({id}, supplier_ref_id),
             supplier_reference_context = coalesce({state}, supplier_reference_context),
             supplier_reference_context_key_version =
                 coalesce({version}, supplier_reference_context_key_version),
             updated_at = now()
         WHERE booking_id = {booking_id} AND line_number = 1"
    )
    .update()
    .await?;
    Ok(())
}

async fn write_terms(tx: &mut Transaction<'_>, booking_id: &str, booked: &BookedTerms<'_>) -> Result<()> {
    let BookedTerms {
        board, price_change, ..
    } = *booked;
    let supplier_amount = Money(booked.supplier_amount);
    db::query!(
        tx,
        "UPDATE own_portal.booking_lines
         SET supplier_amount = {supplier_amount}, price_change = {price_change}::text::jsonb,
             board_type = coalesce(nullif({board}, ''), board_type)
         WHERE booking_id = {booking_id} AND line_number = 1"
    )
    .update()
    .await?;
    Ok(())
}

fn amounts(ledger: &Ledger) -> [Money; 6] {
    let Ledger {
        sar,
        usd,
        eur,
        to_sar_rate,
        to_usd_rate,
        to_eur_rate,
    } = *ledger;
    [sar, usd, eur, to_sar_rate, to_usd_rate, to_eur_rate].map(Money)
}

fn rooms_document(rooms: &[BookingRoom]) -> Result<Option<String>> {
    if rooms.is_empty() {
        return Ok(None);
    }
    Ok(Some(json::to_raw(&rooms)?.get().to_owned()))
}

fn terms_document(terms: &Terms) -> Result<Option<String>> {
    if *terms == Terms::default() {
        return Ok(None);
    }
    Ok(Some(json::to_raw(terms)?.get().to_owned()))
}

/// The text up to `most` bytes, never through the middle of a character.
pub(crate) fn clipped(text: &str, most: usize) -> &str {
    &text[..text.floor_char_boundary(most)]
}
