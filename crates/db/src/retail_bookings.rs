//! `own_portal.retail_bookings`: what agencies booked on the retail site, and what their whole chain owes for it.
//!
//! ```text
//! pending ──> confirmed | on_request ──> cancelling ──> cancelled
//!    │                                       └────────> cancel_review    nobody knows whether the supplier did it
//!    └──────> failed                    every charge is given back
//! ```
//!
//! A row is written together with the charges, before anybody is asked to book: two bookings at once must not spend the
//! same credit, and a crash in between must leave something to be found. A pending row that has an itinerary follows a
//! create whose outcome the supplier has not told yet.
//!
//! Every step names the status it starts from, so of two processes only one takes it.

use jiff::Timestamp;
use jiff::civil::Date;
use laravel::Result;
use laravel::db::{self, AssertSqlSafe, Builder, Transaction};
use serde::{Deserialize, Serialize};

use abeds_foundation::json;

use crate::{Money, pattern};

pub const PENDING: &str = "pending";
pub const CONFIRMED: &str = "confirmed";
/// Booked, and the hotel still has to say yes.
pub const ON_REQUEST: &str = "on_request";
pub const FAILED: &str = "failed";
pub const CANCELLED: &str = "cancelled";

/// The ways to pay.
pub const CREDIT: &str = "credit";
pub const CARD: &str = "card";

/// The most rows of a list that are answered at a time, and how many when nobody says.
const MAX_PAGE: i64 = 200;
const USUAL_PAGE: i64 = 50;

/// What one level of the chain owes the one above it for a booking.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Charge {
    pub agency_id: i64,
    /// What the level above earns on this one.
    pub percent: f64,
    /// In the currency of the booking.
    pub net_total: f64,
    /// The same in the agency's credit currency, as the ledger has it.
    pub credit_currency: String,
    pub credit_amount: f64,
    /// What the customer paid us by card for the booking, in the credit currency. It pays every level.
    #[serde(skip_serializing_if = "is_zero")]
    pub card_credit: f64,
}

/// One requested room. The Go service reads and writes these documents too, so the names are fixed.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Room {
    /// Counted from 0.
    pub room_index: i64,
    pub room_name: String,
    pub board_type: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub board_name: String,
    pub adults: i64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children_ages: Vec<i64>,
    /// What the agency pays for this room and what it asks for it. Left out when the rooms have one price together.
    #[serde(skip_serializing_if = "is_zero")]
    pub net_total: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub sale_total: f64,
    /// `cancelled`, or `cancel_review` while nobody knows. Empty for a room that nobody cancelled.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cancelled_at: Option<Timestamp>,
    /// What the agency got back and was charged, in the currency of the booking.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agency_refund: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agency_penalty: Option<f64>,
    /// The share the refund was, so that a bill made later has the same numbers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refund_ratio: Option<f64>,
    /// When a cancellation was asked for that is under review. Its terms are those of this moment.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review_requested_at: Option<Timestamp>,
}

impl Room {
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.status == CANCELLED
    }
}

/// A booking as it is stored. What is not serialized is for nobody at the agency.
#[derive(Clone, Debug, Default, Serialize, db::FromRow)]
pub struct RetailBooking {
    pub id: i64,
    pub itinerary_id: Option<String>,
    pub agency_id: i64,
    pub agency_name: String,
    pub user_id: i64,
    /// Our own name when an operator booked for the agency.
    pub user_name: String,
    pub status: String,
    /// The supplier's own property, whose name and address the guest gets.
    pub property_id: String,
    pub hotel_name: String,
    /// This and the board are those of the first room.
    pub room_name: String,
    pub board_type: String,
    pub board_name: String,
    pub checkin: Date,
    pub checkout: Date,
    pub nights: i32,
    pub adults: i32,
    pub guest_first_name: String,
    pub guest_last_name: String,
    pub guest_email: String,
    pub guest_phone: String,
    pub special_requests: String,
    pub currency: String,
    /// What the agency pays, and what it asks its customer for. They never change.
    pub net_total: f64,
    pub sale_total: f64,
    pub markup_percent: f64,
    /// From the root down to the agency.
    #[db(json)]
    #[serde(skip)]
    pub chain: Vec<Charge>,
    /// Empty for a booking from before there were several rooms.
    #[db(json)]
    #[serde(skip)]
    pub rooms: Vec<Room>,
    #[serde(skip)]
    pub supplier_total: f64,
    #[serde(skip)]
    pub supplier_currency: String,
    /// In the agency's terms, as is the deadline.
    pub refundability: String,
    #[serde(rename = "cancel_deadline")]
    pub agency_deadline: Option<Timestamp>,
    #[serde(skip)]
    pub supplier_deadline: Option<Timestamp>,
    /// How much earlier than for us free cancellation ended for the agency.
    #[serde(skip)]
    pub buffer_hours: i32,
    /// [`CREDIT`] or [`CARD`].
    pub payment_method: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payment_session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replaces_booking_id: Option<i64>,
    /// Why it failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub cancelled_at: Option<Timestamp>,
    pub cancelled_by: Option<String>,
    #[serde(skip)]
    pub supplier_refund: Option<f64>,
    pub agency_refund: Option<f64>,
    /// What the card was charged, in the currency of the booking. 0 for a booking on credit and for a card booking from
    /// before this was kept.
    #[serde(skip_serializing_if = "is_zero")]
    pub card_amount: f64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub card_commission_mode: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl RetailBooking {
    /// Booked at a supplier and not cancelled, nor being cancelled.
    #[must_use]
    pub fn is_live(&self) -> bool {
        matches!(&*self.status, CONFIRMED | ON_REQUEST)
    }

    #[must_use]
    pub fn is_paid_by_card(&self) -> bool {
        self.payment_method == CARD
    }

    /// The itinerary of a create whose outcome is not known yet.
    #[must_use]
    pub fn followed_itinerary(&self) -> Option<&str> {
        let itinerary_id = self.itinerary_id.as_deref().filter(|id| !id.is_empty());
        itinerary_id.filter(|_| self.status == PENDING)
    }
}

// A macro, because `concat!` takes literals only.
macro_rules! columns {
    () => {
        "b.id, b.itinerary_id, b.agency_id, a.name AS agency_name, b.user_id,
         CASE WHEN EXISTS (SELECT 1 FROM own_portal.retail_operator_actions ours
                           WHERE ours.retail_booking_id = b.id AND ours.action = 'book')
              THEN 'ArabiaBeds' ELSE u.full_name END AS user_name,
         b.status, b.property_id, b.hotel_name, b.room_name, b.board_type, b.board_name, b.checkin, b.checkout,
         b.nights, b.adults, b.guest_first_name, b.guest_last_name, b.guest_email, b.guest_phone, b.special_requests,
         b.currency, b.net_total::float8 AS net_total, b.sale_total::float8 AS sale_total,
         b.markup_percent::float8 AS markup_percent, b.chain, coalesce(b.rooms, '[]') AS rooms,
         b.supplier_total::float8 AS supplier_total, b.supplier_currency, b.refundability, b.agency_deadline,
         b.supplier_deadline, b.buffer_hours, b.payment_method, b.payment_session_id, b.replaces_booking_id, b.error,
         b.cancelled_at, b.cancelled_by, b.supplier_refund::float8 AS supplier_refund,
         b.agency_refund::float8 AS agency_refund, coalesce(b.card_amount, 0)::float8 AS card_amount,
         coalesce(b.card_commission_mode, '') AS card_commission_mode, b.created_at, b.updated_at"
    };
}

pub async fn find(id: i64) -> Result<Option<RetailBooking>> {
    bookings()
        .filter(db::raw!("b.id = {id}"))
        .select([db::raw!(AssertSqlSafe(columns!()))])
        .first()
        .await
}

/// A booking of the agency `above` or of one below it. Any other is not there for `above`.
pub async fn find_below(above: i64, id: i64) -> Result<Option<RetailBooking>> {
    let filter = Filter {
        above,
        ..Default::default()
    };
    filter
        .reachable()
        .filter(db::raw!("b.id = {id}"))
        .select([db::raw!(AssertSqlSafe(columns!()))])
        .first()
        .await
}

fn bookings() -> Builder {
    db::table("own_portal.retail_bookings as b")
        .join("own_portal.retail_agencies as a", db::raw!("a.id = b.agency_id"))
        .join("own_portal.retail_users as u", db::raw!("u.id = b.user_id"))
}

/// Which bookings a list shows. An empty text leaves its field open.
#[derive(Clone, Copy, Debug, Default)]
pub struct Filter<'a> {
    /// The list has the bookings of this agency and of everything below it.
    pub above: i64,
    pub agency_id: Option<i64>,
    pub user_id: Option<i64>,
    /// Without one the list has every booking but the failed ones.
    pub status: &'a str,
    /// Part of a hotel's name, of the guest's name or e-mail, or of an itinerary.
    pub text: &'a str,
    /// The first and the last day of arrival, in any form the database reads as a date. For another text the list
    /// fails with an error that [`is_unreadable_date`](crate::bookings::is_unreadable_date) knows.
    pub from: &'a str,
    pub to: &'a str,
    /// The same for the day on which a booking was made.
    pub made_from: &'a str,
    pub made_to: &'a str,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Order {
    #[default]
    Newest,
    Arrival,
}

impl Filter<'_> {
    fn reachable(&self) -> Builder {
        let above = self.above;
        bookings().filter(db::raw!(
            "b.agency_id IN (SELECT descendant_id FROM own_portal.retail_agency_closure WHERE ancestor_id = {above})"
        ))
    }

    pub(crate) fn query(&self) -> Builder {
        let Self {
            status,
            from,
            to,
            made_from,
            made_to,
            ..
        } = *self;
        let mut query = self.reachable();
        if let Some(agency_id) = self.agency_id {
            query = query.filter(db::raw!("b.agency_id = {agency_id}"));
        }
        if let Some(user_id) = self.user_id {
            query = query.filter(db::raw!("b.user_id = {user_id}"));
        }
        query = if status.is_empty() {
            query.filter(db::raw!("b.status <> {FAILED}"))
        } else {
            query.filter(db::raw!("b.status = {status}"))
        };
        let text = self.text.trim();
        if !text.is_empty() {
            let text = pattern::containing(text);
            query = query.filter(db::raw!(
                "(b.hotel_name ILIKE {text} OR b.guest_last_name ILIKE {text} OR b.guest_first_name ILIKE {text}
                  OR b.guest_email ILIKE {text} OR b.itinerary_id ILIKE {text})"
            ));
        }
        if !from.is_empty() {
            query = query.filter(db::raw!("b.checkin >= {from}::text::date"));
        }
        if !to.is_empty() {
            query = query.filter(db::raw!("b.checkin <= {to}::text::date"));
        }
        if !made_from.is_empty() {
            query = query.filter(db::raw!("b.created_at >= {made_from}::text::date"));
        }
        if !made_to.is_empty() {
            query = query.filter(db::raw!("b.created_at < {made_to}::text::date + 1"));
        }
        query
    }
}

/// How many rows a page has. One that is none, or more than the most, is the usual one.
pub(crate) fn size_of_page(limit: i64) -> i64 {
    if (1..=MAX_PAGE).contains(&limit) {
        limit
    } else {
        USUAL_PAGE
    }
}

/// One page of a list, and how many bookings the whole list has.
pub async fn page(filter: &Filter<'_>, order: Order, limit: i64, offset: i64) -> Result<(u64, Vec<RetailBooking>)> {
    let limit = size_of_page(limit);
    let total = filter.query().count().await?;
    let query = filter.query().select([db::raw!(AssertSqlSafe(columns!()))]);
    let query = match order {
        Order::Newest => query.latest("b.created_at").latest("b.id"),
        Order::Arrival => query.oldest("b.checkin").oldest("b.id"),
    };
    let page = query.offset(offset.max(0).unsigned_abs()).limit(limit.unsigned_abs());
    Ok((total, page.get().await?))
}

/// One page of the bookings of an organization that a supplier has accepted, and how many there are: the latest departure
/// first. `text` is part of the name of the hotel, the guest or the agency, or of an itinerary.
///
/// With `left_by` only those that wait for their invoice, with the longest wait first: confirmed, and the guest has left
/// by that day.
pub async fn to_invoice(
    organization_id: i64,
    left_by: Option<Date>,
    text: &str,
    limit: i64,
    offset: i64,
) -> Result<(u64, Vec<RetailBooking>)> {
    let mut query = bookings().filter(db::raw!(
        "a.organization_id = {organization_id} AND b.itinerary_id IS NOT NULL AND b.status NOT IN ({FAILED}, {PENDING})"
    ));
    let text = text.trim();
    if !text.is_empty() {
        let text = pattern::containing(text);
        query = query.filter(db::raw!(
            "(b.hotel_name ILIKE {text} OR b.guest_last_name ILIKE {text} OR b.guest_first_name ILIKE {text}
              OR b.itinerary_id ILIKE {text} OR a.name ILIKE {text})"
        ));
    }
    if let Some(day) = left_by {
        query = query.filter(db::raw!(
            "b.status = {CONFIRMED} AND b.checkout <= {day}
             AND NOT EXISTS (SELECT 1 FROM own_portal.retail_booking_invoices i WHERE i.booking_id = b.id)"
        ));
    }
    let total = query.clone().count().await?;
    let page = query.select([db::raw!(AssertSqlSafe(columns!()))]);
    let page = match left_by {
        Some(_) => page.oldest("b.checkout").oldest("b.id"),
        None => page.latest("b.checkout").latest("b.id"),
    };
    let limit = size_of_page(limit).unsigned_abs();
    let page = page.offset(offset.max(0).unsigned_abs()).limit(limit);
    Ok((total, page.get().await?))
}

/// A booking that is about to be made. The fields are those of [`RetailBooking`].
#[derive(Clone, Debug)]
pub struct NewRetailBooking<'a> {
    pub agency_id: i64,
    pub user_id: i64,
    pub property_id: &'a str,
    pub hotel_name: &'a str,
    pub room_name: &'a str,
    pub board_type: &'a str,
    pub board_name: &'a str,
    pub checkin: Date,
    pub checkout: Date,
    pub nights: u32,
    pub adults: i64,
    pub rooms: &'a [Room],
    pub guest_first_name: &'a str,
    pub guest_last_name: &'a str,
    pub guest_email: &'a str,
    pub guest_phone: &'a str,
    pub special_requests: &'a str,
    pub currency: &'a str,
    pub net_total: f64,
    pub sale_total: f64,
    pub markup_percent: f64,
    pub chain: &'a [Charge],
    pub supplier_total: f64,
    pub supplier_currency: &'a str,
    pub refundability: &'a str,
    pub agency_deadline: Option<Timestamp>,
    pub supplier_deadline: Option<Timestamp>,
    pub buffer_hours: i64,
    /// `None` for a booking on credit.
    pub card: Option<CardPayment<'a>>,
    /// The booking that is cancelled once this one is confirmed: see [`take_replacement`].
    pub replaces: Option<i64>,
}

/// The card payment of a new booking. What it pays at every level is in the chain.
#[derive(Clone, Copy, Debug)]
pub struct CardPayment<'a> {
    pub id: &'a str,
    /// In the currency of the booking, as is the commission.
    pub amount: f64,
    pub commission_mode: &'a str,
    /// The agency's own markup, which we owe it now. 0 when the card was not charged for it.
    pub commission: f64,
}

/// Writes a pending booking and what every level owes for it. The chain must be held
/// ([`credit::hold_chain`](crate::credit::hold_chain)) in the same transaction.
pub async fn reserve(tx: &mut Transaction<'_>, booking: &NewRetailBooking<'_>, actor: &str) -> Result<i64> {
    let NewRetailBooking {
        agency_id,
        user_id,
        property_id,
        hotel_name,
        room_name,
        board_type,
        board_name,
        checkin,
        checkout,
        nights,
        adults,
        guest_first_name,
        guest_last_name,
        guest_email,
        guest_phone,
        special_requests,
        currency,
        markup_percent,
        supplier_currency,
        refundability,
        agency_deadline,
        supplier_deadline,
        buffer_hours,
        card,
        replaces,
        ..
    } = *booking;
    let payment_method = if card.is_some() { CARD } else { CREDIT };
    let payment_id = card.map(|card| card.id);
    let card_amount = card.map(|card| Money(card.amount));
    let commission_mode = card.map(|card| card.commission_mode);
    let is_replacing = replaces.is_some();
    let nights = i64::from(nights);
    let [net, sale, supplier] = [booking.net_total, booking.sale_total, booking.supplier_total].map(Money);
    let markup = Money(markup_percent);
    let chain = json::to_raw(&booking.chain)?.get().to_owned();
    let rooms = json::to_raw(&booking.rooms)?.get().to_owned();
    let id = db::query!(
        tx,
        "INSERT INTO own_portal.retail_bookings
             (agency_id, user_id, status, property_id, hotel_name, room_name, board_type, board_name, checkin, checkout,
              nights, adults, rooms, guest_first_name, guest_last_name, guest_email, guest_phone, special_requests,
              currency, net_total, sale_total, markup_percent, chain, supplier_total, supplier_currency, refundability,
              supplier_deadline, agency_deadline, buffer_hours, payment_method, payment_session_id, card_amount,
              card_commission_mode, replaces_booking_id, cancel_replaced_on_confirm)
         VALUES ({agency_id}, {user_id}, {PENDING}, {property_id}, {hotel_name}, {room_name}, {board_type},
             {board_name}, {checkin}, {checkout}, {nights}, {adults}, {rooms}::text::jsonb, {guest_first_name},
             {guest_last_name}, {guest_email}, {guest_phone}, {special_requests}, {currency}, {net}, {sale}, {markup},
             {chain}::text::jsonb, {supplier}, {supplier_currency}, {refundability}, {supplier_deadline},
             {agency_deadline}, {buffer_hours}, {payment_method}, {payment_id}, {card_amount}::numeric,
             {commission_mode}, {replaces}, {is_replacing})
         RETURNING id"
    )
    .insert_returning_id()
    .await?;
    let id: i64 = id.ok_or_else(|| laravel::Error::msg("a new booking was not returned"))?;
    if let Some(card) = card.filter(|card| card.commission > 0.0) {
        let commission = Money(card.commission);
        db::query!(
            tx,
            "INSERT INTO own_portal.retail_commissions_payable (agency_id, booking_id, amount, currency)
             VALUES ({agency_id}, {id}, {commission}, {currency})"
        )
        .insert()
        .await?;
    }
    let note = format!("{hotel_name} {checkin}");
    for charge in booking.chain {
        let Charge {
            agency_id,
            credit_currency,
            ..
        } = charge;
        let amount = Money(charge.credit_amount);
        db::query!(
            tx,
            "INSERT INTO own_portal.retail_ledger (agency_id, booking_id, kind, amount, currency, note, created_by)
             VALUES ({agency_id}, {id}, 'booking', {amount}, {credit_currency}, {note}, {actor})"
        )
        .insert()
        .await?;
        if charge.card_credit > 0.0 {
            let paid = Money(-charge.card_credit);
            db::query!(
                tx,
                "INSERT INTO own_portal.retail_ledger (agency_id, booking_id, kind, amount, currency, note, created_by)
                 VALUES ({agency_id}, {id}, 'card_payment', {paid}, {credit_currency}, 'paid by card', {actor})"
            )
            .insert()
            .await?;
        }
    }
    Ok(id)
}

/// Writes down that a pending booking was made. `None` when it is not pending any more, and otherwise whether it takes the
/// place of another one that is still there.
pub async fn confirm(id: i64, itinerary_id: &str, status: &str) -> Result<Option<bool>> {
    db::query!(
        "UPDATE own_portal.retail_bookings new
         SET itinerary_id = {itinerary_id}, status = {status}, updated_at = now()
         WHERE id = {id} AND status = {PENDING}
         RETURNING EXISTS (SELECT FROM own_portal.retail_bookings old
                           WHERE old.id = new.replaces_booking_id AND old.status IN ({CONFIRMED}, {ON_REQUEST}))"
    )
    .scalar::<bool>()
    .await
}

/// Lets a pending booking follow a create whose outcome is not known yet. Its charges stay. `false` when it is not
/// pending any more or follows one already.
pub async fn follow(id: i64, itinerary_id: &str) -> Result<bool> {
    let updated = db::query!(
        "UPDATE own_portal.retail_bookings SET itinerary_id = {itinerary_id}, updated_at = now()
         WHERE id = {id} AND status = {PENDING} AND itinerary_id IS NULL"
    )
    .update()
    .await?;
    Ok(updated > 0)
}

/// Writes down that a pending booking was not made and gives every charge back. `false` when it is not pending any
/// more, and then nothing is given back.
pub async fn fail(tx: &mut Transaction<'_>, id: i64, reason: &str, actor: &str) -> Result<bool> {
    let updated = db::query!(
        tx,
        "UPDATE own_portal.retail_bookings
         SET status = {FAILED}, error = {reason}, cancel_replaced_on_confirm = FALSE, updated_at = now()
         WHERE id = {id} AND status = {PENDING}"
    )
    .update()
    .await?;
    if updated == 0 {
        return Ok(false);
    }
    db::query!(
        tx,
        "INSERT INTO own_portal.retail_ledger (agency_id, booking_id, kind, amount, currency, note, created_by)
         SELECT agency_id, booking_id, 'booking_reversal', -amount, currency, 'supplier booking failed', {actor}
         FROM own_portal.retail_ledger WHERE booking_id = {id} AND kind IN ('booking', 'card_payment')
         ORDER BY id"
    )
    .insert()
    .await?;
    // Nobody earns anything on it.
    db::query!(
        tx,
        "DELETE FROM own_portal.retail_commissions_payable WHERE booking_id = {id}"
    )
    .delete()
    .await?;
    Ok(true)
}

/// Confirms the bookings on request whose hotel has said yes, and returns them.
pub async fn confirm_answered() -> Result<Vec<i64>> {
    let confirmed = db::query!(
        "UPDATE own_portal.retail_bookings ours SET status = {CONFIRMED}, updated_at = now()
         FROM own_portal.bookings p
         WHERE ours.status = {ON_REQUEST} AND p.itinerary_id = ours.itinerary_id AND p.status = 'CONFIRMED'
         RETURNING ours.id"
    );
    confirmed
        .select_as::<(i64,)>()
        .await
        .map(|rows| rows.into_iter().map(|(id,)| id).collect())
}

/// A booking made in place of another one, whose answer is there.
#[derive(Debug, db::FromRow)]
pub struct Replacement {
    pub id: i64,
    pub status: String,
    pub itinerary_id: String,
    /// The old booking.
    pub replaces: i64,
    /// Whoever made the change.
    pub user_email: String,
}

/// The replacements that no longer wait for the hotel, the oldest first. One that is being cancelled can still go back to
/// where it was, so it is not decided.
pub async fn decided_replacements() -> Result<Vec<Replacement>> {
    let decided = db::query!(
        "SELECT b.id, b.status, coalesce(b.itinerary_id, '') AS itinerary_id, b.replaces_booking_id AS replaces,
             u.email AS user_email
         FROM own_portal.retail_bookings b JOIN own_portal.retail_users u ON u.id = b.user_id
         WHERE b.cancel_replaced_on_confirm AND b.replaces_booking_id IS NOT NULL
             AND b.status IN ({CONFIRMED}, {FAILED}, {CANCELLED})
         ORDER BY b.id"
    );
    decided.select_as().await
}

/// Takes the note that a booking replaces another one. Whoever gets `true` cancels the old one.
pub async fn take_replacement(id: i64) -> Result<bool> {
    let taken = db::query!(
        "UPDATE own_portal.retail_bookings SET cancel_replaced_on_confirm = FALSE, updated_at = now()
         WHERE id = {id} AND cancel_replaced_on_confirm"
    );
    Ok(taken.update().await? > 0)
}

/// The new and the old booking of a change that is not over and has this booking on either side.
pub async fn open_change_of(id: i64) -> Result<Option<(i64, i64)>> {
    let change = db::query!(
        "SELECT id, replaces_booking_id FROM own_portal.retail_bookings
         WHERE cancel_replaced_on_confirm AND (id = {id} OR replaces_booking_id = {id})
             AND status NOT IN ({FAILED}, {CANCELLED})
         LIMIT 1"
    );
    change.select_one_as().await
}

pub async fn write_guest(id: i64, first_name: &str, last_name: &str, email: &str, phone: &str) -> Result<()> {
    db::query!(
        "UPDATE own_portal.retail_bookings
         SET guest_first_name = {first_name}, guest_last_name = {last_name}, guest_email = {email},
             guest_phone = {phone}, updated_at = now()
         WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(())
}

/// The bookings whose outcome can be written down, the oldest first: those that follow a create that has ended, and
/// those that were written before `lost_before` and follow none, because a crash came in between. The ones that still
/// wait for their supplier are left out, or a batch full of them would keep the others from their turn.
pub async fn without_outcome(lost_before: Timestamp, limit: i64) -> Result<Vec<RetailBooking>> {
    bookings()
        .filter(db::raw!(
            "b.status = {PENDING} AND CASE WHEN b.itinerary_id IS NULL THEN b.created_at < {lost_before}
                 ELSE NOT EXISTS (SELECT 1 FROM own_portal.bookings p
                                  WHERE p.itinerary_id = b.itinerary_id AND p.status = 'BOOKING') END"
        ))
        .select([db::raw!(AssertSqlSafe(columns!()))])
        .oldest("b.id")
        .limit(limit.unsigned_abs())
        .get()
        .await
}

fn is_zero(amount: &f64) -> bool {
    *amount == 0.0
}
