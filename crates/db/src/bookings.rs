//! `own_portal.bookings`: a booking as it is read, by its client, in lists and for the portal.
//!
//! A row begins as an attempt ([`creates`](crate::creates)). An attempt under way or failed is no booking:
//! a client never sees one. An operator does, because somebody has to look after it.

use jiff::Timestamp;
use jiff::civil::Date;
use laravel::Result;
use laravel::db::{self, AssertSqlSafe, Builder, Transaction};
use serde::{Deserialize, Serialize};

use crate::booking_room::{BookingRoom, TaxLine, TermsLink};

/// Columns of a [`Booking`]. A macro, because `concat!` takes literals only. A document of another form
/// counts as none, so that one such row does not take a whole list with it.
macro_rules! columns {
    () => {
        "booking_id, itinerary_id, client_id, coalesce(client_reference, '') AS client_reference, property_id,
         coalesce(property_name, '') AS property_name, coalesce(room_id, '') AS room_id,
         coalesce(room_name, '') AS room_name, coalesce(rate_plan_id, '') AS rate_id,
         checkin_date AS checkin, checkout_date AS checkout, occupancy::bigint AS adults,
         coalesce(room_count, 1)::bigint AS room_count, status, total_amount::float8 AS total, currency,
         refundable, customer_first_name AS guest_first_name, customer_last_name AS guest_last_name,
         customer_email AS guest_email, coalesce(customer_phone, '') AS guest_phone,
         coalesce(special_instructions, '') AS special_instructions,
         coalesce(hcn, '') AS hotel_confirmation_number, created_at, updated_at,
         coalesce(sale_sar, 0)::float8 AS sale_sar, coalesce(sale_to_sar_rate, 0)::float8 AS sale_to_sar_rate,
         coalesce(sale_usd, 0)::float8 AS sale_usd, coalesce(sale_to_usd_rate, 0)::float8 AS sale_to_usd_rate,
         coalesce(sale_eur, 0)::float8 AS sale_eur, coalesce(sale_to_eur_rate, 0)::float8 AS sale_to_eur_rate,
         supplier_id, coalesce(supplier_code, '') AS supplier_code,
         coalesce(request_session_id, '') AS session_id,
         cancel_refund_amount::float8 AS cancel_refund, cancel_penalty_amount::float8 AS cancel_penalty,
         CASE jsonb_typeof(rate_terms) WHEN 'object' THEN rate_terms ELSE '{}' END AS terms,
         CASE jsonb_typeof(rooms) WHEN 'array' THEN rooms ELSE '[]' END AS rooms"
    };
}

/// A booking as it is stored. The supplier's fields are for our own people only.
#[derive(Clone, Debug, Default, PartialEq, db::FromRow)]
pub struct Booking {
    pub booking_id: String,
    pub itinerary_id: String,
    /// `None` for a booking an operator made in the portal.
    pub client_id: Option<String>,
    pub client_reference: String,
    pub property_id: String,
    pub property_name: String,
    /// This and the next two are those of the first room.
    pub room_id: String,
    pub room_name: String,
    /// The supplier's own rate code.
    pub rate_id: String,
    pub checkin: Date,
    pub checkout: Date,
    pub adults: i64,
    pub room_count: i64,
    pub status: String,
    /// What the client pays. It never changes.
    pub total: f64,
    pub currency: String,
    pub refundable: bool,
    pub guest_first_name: String,
    pub guest_last_name: String,
    pub guest_email: String,
    pub guest_phone: String,
    pub special_instructions: String,
    pub hotel_confirmation_number: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub sale_sar: f64,
    pub sale_to_sar_rate: f64,
    pub sale_usd: f64,
    pub sale_to_usd_rate: f64,
    pub sale_eur: f64,
    pub sale_to_eur_rate: f64,
    pub supplier_id: Option<i64>,
    pub supplier_code: String,
    pub session_id: String,
    /// What the client got back for the cancelled booking and what it was charged. `None` until then, and
    /// for bookings that were cancelled before this was kept.
    pub cancel_refund: Option<f64>,
    pub cancel_penalty: Option<f64>,
    #[db(json)]
    pub terms: Terms,
    #[db(json)]
    pub rooms: Vec<BookingRoom>,
}

impl Booking {
    /// The booking as a whole. Single rooms can be cancelled while it is not.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.status.eq_ignore_ascii_case("CANCELLED")
    }
}

/// What the supplier stated about the price when it was booked.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Terms {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tax_lines: Vec<TaxLine>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub remarks: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub terms_links: Vec<TermsLink>,
}

/// An amount in the currencies of our books, with the rates it was converted at. Reports read these, so
/// they never convert at a rate of another day.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ledger {
    pub sar: f64,
    pub usd: f64,
    pub eur: f64,
    pub to_sar_rate: f64,
    pub to_usd_rate: f64,
    pub to_eur_rate: f64,
}

/// A booking of the client, or any row for an operator, who has no `client_id`.
pub async fn find(itinerary_id: &str, client_id: Option<&str>) -> Result<Option<Booking>> {
    visible(itinerary_id, client_id)
        .select([db::raw!(AssertSqlSafe(columns!()))])
        .first()
        .await
}

/// Like [`find`], and nobody else changes the row before the transaction ends.
pub async fn lock(_: &mut Transaction<'_>, itinerary_id: &str, client_id: Option<&str>) -> Result<Option<Booking>> {
    visible(itinerary_id, client_id)
        .select([db::raw!(AssertSqlSafe(columns!()))])
        .lock_for_update()
        .first()
        .await
}

/// The status of a client's booking or attempt. `None` when it never had such an itinerary.
pub async fn status_of(itinerary_id: &str, client_id: &str) -> Result<Option<String>> {
    db::query!(
        "SELECT upper(status) FROM own_portal.bookings
         WHERE itinerary_id = {itinerary_id} AND client_id = {client_id}"
    )
    .scalar()
    .await
}

/// The itinerary is no part of the [`Filter`], for which an empty one means any booking.
fn visible(itinerary_id: &str, client_id: Option<&str>) -> Builder {
    let filter = Filter {
        client_id,
        ..Default::default()
    };
    filter.query().filter(db::raw!("itinerary_id = {itinerary_id}"))
}

/// What the client made under its own reference, an attempt under way included. A failed one gave the
/// reference up.
pub async fn find_by_reference(client_id: &str, reference: &str) -> Result<Option<Booking>> {
    db::default_connection()?
        .query(concat!(
            "SELECT ",
            columns!(),
            " FROM own_portal.bookings WHERE client_id = $1 AND client_reference = $2"
        ))
        .bind(client_id)
        .bind(reference)
        .select_one_as()
        .await
}

/// Which bookings a list shows. An empty text leaves its field open.
#[derive(Clone, Copy, Debug, Default)]
pub struct Filter<'a> {
    /// `None` for an operator, who sees the bookings of everybody and the attempts too.
    pub client_id: Option<&'a str>,
    pub status: &'a str,
    pub property_id: &'a str,
    pub itinerary_id: &'a str,
    pub client_reference: &'a str,
    pub email: &'a str,
    /// The first and the last day of arrival, in any form the database reads as a date. For another
    /// text the list fails with an error that [`is_unreadable_date`] knows.
    pub checkin_from: &'a str,
    pub checkin_to: &'a str,
    /// The same for the day on which a booking was made.
    pub made_from: &'a str,
    pub made_to: &'a str,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Order {
    #[default]
    Newest,
    Oldest,
    Arrival,
}

impl Filter<'_> {
    pub(crate) fn query(&self) -> Builder {
        let Self {
            status,
            property_id,
            itinerary_id,
            client_reference,
            email,
            checkin_from,
            checkin_to,
            made_from,
            made_to,
            ..
        } = *self;
        let mut query = db::table("own_portal.bookings");
        if let Some(client_id) = self.client_id {
            query = query.filter(db::raw!(
                "client_id = {client_id} AND status NOT IN ('BOOKING', 'FAILED')"
            ));
        }
        if !status.is_empty() {
            query = query.filter(db::raw!("upper(status) = upper({status})"));
        }
        if !property_id.is_empty() {
            query = query.filter(db::raw!("property_id = {property_id}"));
        }
        if !itinerary_id.is_empty() {
            query = query.filter(db::raw!("itinerary_id = {itinerary_id}"));
        }
        if !client_reference.is_empty() {
            query = query.filter(db::raw!("client_reference = {client_reference}"));
        }
        if !email.is_empty() {
            query = query.filter(db::raw!("lower(customer_email) = lower({email})"));
        }
        if !checkin_from.is_empty() {
            query = query.filter(db::raw!("checkin_date >= {checkin_from}::text::date"));
        }
        if !checkin_to.is_empty() {
            query = query.filter(db::raw!("checkin_date <= {checkin_to}::text::date"));
        }
        if !made_from.is_empty() {
            query = query.filter(db::raw!("created_at >= {made_from}::text::date"));
        }
        if !made_to.is_empty() {
            query = query.filter(db::raw!("created_at < {made_to}::text::date + 1"));
        }
        query
    }
}

pub async fn count(filter: &Filter<'_>) -> Result<u64> {
    filter.query().count().await
}

pub async fn page(filter: &Filter<'_>, order: Order, offset: u64, limit: u64) -> Result<Vec<Booking>> {
    let query = filter.query().select([db::raw!(AssertSqlSafe(columns!()))]);
    let query = match order {
        Order::Newest => query.latest("created_at").latest("itinerary_id"),
        Order::Oldest => query.oldest("created_at").oldest("itinerary_id"),
        Order::Arrival => query.oldest("checkin_date").oldest("itinerary_id"),
    };
    query.offset(offset).limit(limit).get().await
}

/// Whether a list failed because of a text that is no date.
#[must_use]
pub fn is_unreadable_date(error: &laravel::Error) -> bool {
    let error = error.downcast_ref::<db::DatabaseError>();
    let code = error.and_then(|error| error.as_server_error()?.code.as_deref());
    // Not a date at all, and one like the 31st of June.
    matches!(code, Some("22007" | "22008"))
}

/// Writes the lead guest and the note of a booking that was [`lock`]ed. Gives the time of the change.
pub async fn write_guest(tx: &mut Transaction<'_>, booking: &Booking) -> Result<Option<Timestamp>> {
    let Booking {
        booking_id,
        guest_first_name,
        guest_last_name,
        guest_email,
        guest_phone,
        special_instructions,
        ..
    } = booking;
    db::query!(
        tx,
        "UPDATE own_portal.bookings
         SET customer_first_name = {guest_first_name}, customer_last_name = {guest_last_name},
             customer_email = {guest_email}, customer_phone = {guest_phone},
             special_instructions = {special_instructions}, updated_at = now()
         WHERE booking_id = {booking_id} RETURNING updated_at"
    )
    .scalar()
    .await
}

/// Writes the number the hotel gave a booking that was [`lock`]ed.
pub async fn write_confirmation_number(tx: &mut Transaction<'_>, booking_id: &str, number: &str) -> Result<()> {
    db::query!(
        tx,
        "UPDATE own_portal.bookings SET hcn = nullif(btrim({number}), ''), updated_at = now()
         WHERE booking_id = {booking_id}"
    )
    .update()
    .await?;
    Ok(())
}

/// Confirms a [`lock`]ed booking that was waiting for its hotel, with the lines that were waiting too.
pub async fn confirm(tx: &mut Transaction<'_>, booking_id: &str) -> Result<()> {
    db::query!(
        tx,
        "WITH confirmed AS (
             UPDATE own_portal.bookings SET status = 'CONFIRMED', updated_at = now()
             WHERE booking_id = {booking_id} AND status = 'PENDING'
             RETURNING booking_id
         )
         UPDATE own_portal.booking_lines l SET status = 'CONFIRMED', updated_at = now()
         FROM confirmed WHERE l.booking_id = confirmed.booking_id AND l.status = 'PENDING' AND l.is_active"
    )
    .update()
    .await?;
    Ok(())
}
