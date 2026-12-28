//! `own_portal.booking_room_cancellations` as our operators see it: every attempt to cancel a room, and the ones they
//! have to settle.
//!
//! An attempt is left to them when nobody knows what the supplier did (`unknown`), or when the request that claimed the
//! room died before it could write anything down (`claimed` for a quarter of an hour). They find out, and say whether the
//! room is gone. How an attempt gets there is in [`room_cancellations`].

use abeds_foundation::json::whole_seconds;
use jiff::Timestamp;
use jiff::civil::Date;
use laravel::Result;
use laravel::db::{self, Transaction};
use serde::Serialize;

use crate::Money;
use crate::bookings::Booking;
use crate::cancellations::SupplierFigures;
use crate::room_cancellations::{self, Outcome, end_line, mark_rooms, taken};

/// After this many seconds without a sign a request that claimed a room is gone. It would have ended within a few
/// minutes, with every call to a supplier at its longest.
pub const ABANDONED_AFTER: i64 = 15 * 60;

/// One attempt to cancel a room, with the booking and the supplier it is about.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Attempt {
    pub id: i64,
    pub itinerary_id: String,
    pub booking_id: String,
    #[serde(skip)]
    pub line_id: i64,
    pub room_index: i64,
    /// `claimed`, `cancelled`, `unknown` or `released`.
    pub status: String,
    /// The request it belongs to, which can be about several rooms.
    #[serde(skip)]
    pub claim_id: String,
    /// The request that claimed it is gone.
    pub stale: bool,
    /// An operator can say what became of it.
    pub settleable: bool,
    pub channel: String,
    pub requested_by: String,
    pub reason: String,
    /// The room's part of the total, and what the client gets back and is charged. `None` as long as nobody has worked
    /// that out.
    pub sale_amount: Option<f64>,
    pub partner_refund: Option<f64>,
    pub partner_penalty: Option<f64>,
    pub currency: String,
    pub supplier_refund: Option<f64>,
    pub supplier_penalty: Option<f64>,
    pub supplier_currency: String,
    pub supplier_code: String,
    pub error_message: String,
    pub session_id: String,
    #[serde(serialize_with = "whole_seconds")]
    pub created_at: Timestamp,
    #[serde(serialize_with = "whole_seconds")]
    pub updated_at: Timestamp,
    #[serde(serialize_with = "whole_seconds", skip_serializing_if = "Option::is_none")]
    pub settled_at: Option<Timestamp>,
    pub settled_by: String,
    pub settle_note: String,
    pub hotel_name: String,
    pub checkin_date: Date,
    pub checkout_date: Date,
    pub booking_status: String,
    /// Empty for a booking that an operator made.
    pub client_id: String,
    /// `retail` for an agency, `portal` for an operator and `api_client` for everybody else.
    pub owner_kind: String,
}

/// Which attempts a list shows.
#[derive(Clone, Copy, Debug, Default)]
pub struct Filter<'a> {
    /// Empty for every status.
    pub status: &'a str,
    /// Only those that an operator has to settle.
    pub needs_attention: bool,
    /// Only those with a supplier of this organization.
    pub organization_id: Option<i64>,
}

// Macros, because `concat!` takes literals only.
macro_rules! columns {
    () => {
        "c.id, c.itinerary_id, c.booking_id, c.line_id, c.room_index::bigint AS room_index, c.status, c.claim_id,
         c.status = 'claimed' AND c.updated_at < now() - interval '15 minutes' AS stale,
         c.settled_at IS NULL
             AND (c.status = 'unknown' OR c.status = 'claimed' AND c.updated_at < now() - interval '15 minutes')
             AS settleable, c.channel,
         coalesce(c.requested_by, '') AS requested_by, coalesce(c.reason, '') AS reason,
         c.sale_amount::float8 AS sale_amount,
         c.partner_refund::float8 AS partner_refund, c.partner_penalty::float8 AS partner_penalty,
         coalesce(c.currency, '') AS currency,
         c.supplier_refund::float8 AS supplier_refund, c.supplier_penalty::float8 AS supplier_penalty,
         coalesce(c.supplier_currency, '') AS supplier_currency, coalesce(l.supplier_code, '') AS supplier_code,
         coalesce(c.error_message, '') AS error_message, coalesce(c.session_id, '') AS session_id, c.created_at,
         c.updated_at, c.settled_at, coalesce(c.settled_by, '') AS settled_by,
         coalesce(c.settle_note, '') AS settle_note, coalesce(b.property_name, '') AS hotel_name,
         b.checkin_date, b.checkout_date, coalesce(b.status, '') AS booking_status,
         coalesce(b.client_id, '') AS client_id,
         CASE WHEN coalesce(b.client_id, '') = '' THEN 'portal'
              WHEN starts_with(b.client_id, 'retail:agency:') THEN 'retail'
              ELSE 'api_client' END AS owner_kind"
    };
}

macro_rules! tables {
    () => {
        " FROM own_portal.booking_room_cancellations c
          JOIN own_portal.bookings b ON b.booking_id = c.booking_id
          LEFT JOIN own_portal.booking_lines l ON l.id = c.line_id
          LEFT JOIN own_portal.suppliers s ON s.id = l.supplier_id "
    };
}

macro_rules! filtered {
    () => {
        " WHERE $1 IN ('', c.status) AND ($2::bigint IS NULL OR s.organization_id = $2)
            AND (NOT $3 OR c.status = 'unknown'
                 OR c.status = 'claimed' AND c.updated_at < now() - interval '15 minutes') "
    };
}

pub async fn count(filter: &Filter<'_>) -> Result<i64> {
    let count = db::default_connection()?
        .query(concat!("SELECT count(*)", tables!(), filtered!()))
        .bind(filter.status)
        .bind(filter.organization_id)
        .bind(filter.needs_attention);
    Ok(count.scalar().await?.unwrap_or_default())
}

/// The newest first.
pub async fn page(filter: &Filter<'_>, offset: i64, limit: i64) -> Result<Vec<Attempt>> {
    db::default_connection()?
        .query(concat!(
            "SELECT ",
            columns!(),
            tables!(),
            filtered!(),
            "ORDER BY c.created_at DESC, c.id DESC OFFSET $4 LIMIT $5"
        ))
        .bind(filter.status)
        .bind(filter.organization_id)
        .bind(filter.needs_attention)
        .bind(offset)
        .bind(limit)
        .select_as()
        .await
}

/// The attempts of a booking, the oldest first.
pub async fn of_booking(booking_id: &str) -> Result<Vec<Attempt>> {
    db::default_connection()?
        .query(concat!(
            "SELECT ",
            columns!(),
            tables!(),
            "WHERE c.booking_id = $1 ORDER BY c.created_at, c.id"
        ))
        .bind(booking_id)
        .select_as()
        .await
}

/// Whether the booking is with a supplier of this organization.
pub async fn is_of_organization(booking_id: &str, organization_id: i64) -> Result<bool> {
    let is_ours = db::query!(
        "SELECT EXISTS (SELECT 1 FROM own_portal.booking_lines l JOIN own_portal.suppliers s ON s.id = l.supplier_id
                        WHERE l.booking_id = {booking_id} AND s.organization_id = {organization_id})"
    );
    Ok(is_ours.scalar::<bool>().await? == Some(true))
}

/// Whether the line of an attempt is with a supplier of this organization. A booking can have lines with several.
pub async fn is_line_of_organization(line_id: i64, organization_id: i64) -> Result<bool> {
    let is_ours = db::query!(
        "SELECT EXISTS (SELECT 1 FROM own_portal.booking_lines l JOIN own_portal.suppliers s ON s.id = l.supplier_id
                        WHERE l.id = {line_id} AND s.organization_id = {organization_id})"
    );
    Ok(is_ours.scalar::<bool>().await? == Some(true))
}

/// What an operator found out about a room.
#[derive(Clone, Copy, Debug)]
pub enum Verdict<'a> {
    /// The supplier did cancel it. The first three are for the client and add up like those of an [`Outcome`].
    Cancelled {
        sale: f64,
        refund: f64,
        penalty: f64,
        supplier: SupplierFigures<'a>,
    },
    /// It is still booked.
    NotCancelled,
}

/// What a settlement has left of the booking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settled {
    /// It was the last room.
    pub is_booking_cancelled: bool,
    /// Another room of the same request is open, so nothing of the booking can be cancelled yet.
    pub is_line_held: bool,
    pub active_rooms: i64,
}

/// Settles an attempt of a booking that was [`lock`](crate::bookings::lock)ed, and that is still settleable under that
/// lock.
pub async fn settle(
    tx: &mut Transaction<'_>,
    booking: &Booking,
    attempt: &Attempt,
    verdict: Verdict<'_>,
    by: &str,
    note: &str,
    now: Timestamp,
) -> Result<Settled> {
    let Attempt {
        id, line_id, claim_id, ..
    } = attempt;
    let booking_id = &booking.booking_id;
    let is_held = db::query!(
        tx,
        "SELECT TRUE FROM own_portal.booking_lines
         WHERE id = {line_id} AND booking_id = {booking_id} AND cancellation_claim_id = {claim_id}
         FOR UPDATE"
    );
    if is_held.scalar::<bool>().await?.is_none() {
        return Err(laravel::Error::msg(
            "the line of an open room cancellation is not held by it",
        ));
    }
    match verdict {
        Verdict::NotCancelled => {
            db::query!(
                tx,
                "UPDATE own_portal.booking_room_cancellations
                 SET status = 'released', settled_at = now(), settled_by = {by}, settle_note = nullif({note}, ''),
                     updated_at = now()
                 WHERE id = {id}"
            )
            .update()
            .await?;
        }
        Verdict::Cancelled {
            sale,
            refund,
            penalty,
            supplier,
        } => {
            write_cancelled(tx, attempt, [sale, refund, penalty], supplier, by, note).await?;
            room_cancellations::check_shares(tx, booking).await?;
            let outcome = Outcome {
                room_index: attempt.room_index,
                is_unknown: false,
                sale,
                refund,
                penalty,
                supplier_refund: supplier.refund,
                supplier_penalty: supplier.penalty,
                supplier_currency: supplier.currency.to_owned(),
                note: String::new(),
            };
            mark_rooms(tx, booking, &[outcome], now).await?;
        }
    }
    let is_line_held = db::query!(
        tx,
        "SELECT EXISTS (SELECT 1 FROM own_portal.booking_room_cancellations
                        WHERE booking_id = {booking_id} AND claim_id = {claim_id} AND status IN ('claimed', 'unknown'))"
    );
    let is_line_held = is_line_held.scalar::<bool>().await? == Some(true);
    let is_booking_cancelled = !is_line_held && end_line(tx, booking, *line_id, claim_id).await?;
    let taken = taken(booking_id).await?;
    let is_active = |index| !taken.iter().any(|room| room.is_cancelled() && room.room_index == index);
    let active_rooms = booking.rooms.iter().filter(|room| is_active(room.room_index)).count();
    Ok(Settled {
        is_booking_cancelled,
        is_line_held,
        active_rooms: active_rooms as i64,
    })
}

async fn write_cancelled(
    tx: &mut Transaction<'_>,
    attempt: &Attempt,
    client: [f64; 3],
    supplier: SupplierFigures<'_>,
    by: &str,
    note: &str,
) -> Result<()> {
    let id = attempt.id;
    let [sale, refund, penalty] = client.map(Money);
    let [supplier_refund, supplier_penalty] = [supplier.refund, supplier.penalty].map(|amount| amount.map(Money));
    let supplier_currency = supplier.currency;
    db::query!(
        tx,
        "UPDATE own_portal.booking_room_cancellations c
         SET status = 'cancelled', settled_at = now(), settled_by = {by}, settle_note = nullif({note}, ''),
             sale_amount = {sale},
             sale_usd = coalesce(c.sale_usd,
                                 CASE WHEN b.total_amount > 0
                                      THEN {sale}::numeric * coalesce(b.sale_usd, b.total_amount) / b.total_amount
                                      ELSE 0 END),
             partner_refund = {refund}, partner_penalty = {penalty}, currency = b.currency,
             supplier_refund = {supplier_refund}, supplier_penalty = {supplier_penalty},
             supplier_currency = nullif({supplier_currency}, ''), updated_at = now()
         FROM own_portal.bookings b
         WHERE c.id = {id} AND b.booking_id = c.booking_id"
    )
    .update()
    .await?;
    Ok(())
}
