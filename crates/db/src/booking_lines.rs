//! `own_portal.booking_lines` as our operators look after them: with which supplier a booking is, and what that costs us.
//!
//! The first line comes with the booking ([`creates`](crate::creates)), and cancelling at the supplier is in
//! [`cancellations`](crate::cancellations). Here an operator writes down what was arranged outside of the platform: a
//! further line, or one of another supplier in place of an old one. The old one stays, cancelled, and the new one
//! points to it.
//!
//! Whoever writes a line has locked the booking before. The numbers of its lines depend on that.

use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, Transaction};
use serde::Serialize;
use serde_json::value::RawValue;

use crate::Money;
use crate::bookings::Ledger;

/// A line with everything we know of it. No client may see one.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct BookingLine {
    pub id: i64,
    pub booking_id: String,
    /// Counted from 1.
    pub line_number: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supplier_id: Option<i64>,
    pub supplier_code: String,
    /// `None` when it was booked over the main login of the supplier.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supplier_account_id: Option<i64>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub supplier_account_code: String,
    /// The supplier's own number for the booking.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub supplier_ref_id: String,
    pub status: String,
    pub is_active: bool,
    /// `initial`, or how it replaced another line.
    pub rebook_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rebooked_from_line_id: Option<i64>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub rebooked_by: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub rebook_reason: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub room_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub room_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub rate_plan_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub board_type: String,
    pub room_count: i32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hcn: String,
    pub cost: f64,
    pub cost_currency: String,
    pub cost_sar: f64,
    pub cost_to_sar_rate: f64,
    pub cost_usd: f64,
    pub cost_to_usd_rate: f64,
    pub cost_eur: f64,
    pub cost_to_eur_rate: f64,
    pub paid_vcc: bool,
    #[db(json)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw_response: Option<Box<RawValue>>,
    /// Which markup rules made our price. `None` for a line that an operator wrote.
    #[db(json)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pricing: Option<Box<RawValue>>,
    /// What the supplier really charges, in the currency of the cost.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supplier_amount: Option<f64>,
    #[db(json)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price_change: Option<Box<RawValue>>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// What an operator arranged with a supplier.
#[derive(Clone, Debug)]
pub struct NewLine<'a> {
    pub supplier_id: i64,
    pub supplier_code: String,
    pub room_id: &'a str,
    pub room_name: &'a str,
    pub rate_plan_id: &'a str,
    pub board_type: &'a str,
    pub room_count: i16,
    pub cost: f64,
    pub currency: String,
    pub cost_ledger: Ledger,
    pub replaces: Option<Replaced<'a>>,
}

/// The line that a new one takes the place of.
#[derive(Clone, Copy, Debug)]
pub struct Replaced<'a> {
    pub line_id: i64,
    pub by: &'a str,
    pub reason: &'a str,
}

/// What decides whether a line can be replaced or numbered.
#[derive(Clone, Debug, db::FromRow)]
pub struct Standing {
    pub is_live: bool,
    pub room_count: i16,
    pub hotel_confirmation_number: String,
}

/// The lines of a booking by their number.
pub async fn of_booking(booking_id: &str) -> Result<Vec<BookingLine>> {
    db::query!(
        "SELECT l.id, l.booking_id, l.line_number::int AS line_number, l.supplier_id, l.supplier_code,
             l.supplier_account_id, coalesce(a.code, '') AS supplier_account_code,
             coalesce(l.supplier_ref_id, '') AS supplier_ref_id, l.status, l.is_active, l.rebook_type,
             l.rebooked_from_line_id, coalesce(l.rebooked_by, '') AS rebooked_by,
             coalesce(l.rebook_reason, '') AS rebook_reason, coalesce(l.room_id, '') AS room_id,
             coalesce(l.room_name, '') AS room_name, coalesce(l.rate_plan_id, '') AS rate_plan_id,
             coalesce(l.board_type, '') AS board_type, l.room_count::int AS room_count, coalesce(l.hcn, '') AS hcn,
             l.cost::float8 AS cost, l.cost_currency, l.cost_sar::float8 AS cost_sar,
             l.cost_to_sar_rate::float8 AS cost_to_sar_rate, l.cost_usd::float8 AS cost_usd,
             l.cost_to_usd_rate::float8 AS cost_to_usd_rate, l.cost_eur::float8 AS cost_eur,
             l.cost_to_eur_rate::float8 AS cost_to_eur_rate, coalesce(l.paid_vcc, FALSE) AS paid_vcc, l.raw_response,
             l.pricing, l.supplier_amount::float8 AS supplier_amount, l.price_change, l.created_at, l.updated_at
         FROM own_portal.booking_lines l
         LEFT JOIN own_portal.supplier_accounts a ON a.id = l.supplier_account_id
         WHERE l.booking_id = {booking_id}
         ORDER BY l.line_number"
    )
    .select_as()
    .await
}

/// Nobody else changes the line before the transaction ends. `None` when the booking has no such line.
pub async fn lock(tx: &mut Transaction<'_>, booking_id: &str, line_id: i64) -> Result<Option<Standing>> {
    db::query!(
        tx,
        "SELECT is_active AND upper(status) <> 'CANCELLED' AS is_live, room_count,
             coalesce(btrim(hcn), '') AS hotel_confirmation_number
         FROM own_portal.booking_lines
         WHERE id = {line_id} AND booking_id = {booking_id}
         FOR UPDATE"
    )
    .select_one_as()
    .await
}

/// Writes a confirmed line behind the others and gives its id.
pub async fn add(tx: &mut Transaction<'_>, booking_id: &str, line: &NewLine<'_>) -> Result<Option<i64>> {
    let NewLine {
        supplier_id,
        ref supplier_code,
        room_id,
        room_name,
        rate_plan_id,
        board_type,
        room_count,
        ref currency,
        ..
    } = *line;
    let cost = Money(line.cost);
    let Ledger { sar, usd, eur, .. } = line.cost_ledger;
    let [sar, usd, eur] = [sar, usd, eur].map(Money);
    let Ledger {
        to_sar_rate,
        to_usd_rate,
        to_eur_rate,
        ..
    } = line.cost_ledger;
    let [to_sar, to_usd, to_eur] = [to_sar_rate, to_usd_rate, to_eur_rate].map(Money);
    let rebook_type = if line.replaces.is_some() { "manual" } else { "initial" };
    let replaced = line.replaces.map(|old| old.line_id);
    let by = line.replaces.map(|old| old.by);
    let reason = line.replaces.map(|old| old.reason);
    db::query!(
        tx,
        "INSERT INTO own_portal.booking_lines (
             booking_id, line_number, supplier_id, supplier_code, status, is_active, rebook_type,
             rebooked_from_line_id, rebooked_by, rebook_reason, room_id, room_name, rate_plan_id, board_type,
             room_count, cost, cost_currency, cost_sar, cost_usd, cost_eur, cost_to_sar_rate, cost_to_usd_rate,
             cost_to_eur_rate, paid_vcc, created_at, updated_at)
         SELECT {booking_id}, coalesce(max(line_number), 0) + 1, {supplier_id}, {supplier_code}, 'CONFIRMED', TRUE,
             {rebook_type}, {replaced}, nullif({by}, ''), nullif({reason}, ''), nullif({room_id}, ''),
             nullif({room_name}, ''), nullif({rate_plan_id}, ''), nullif({board_type}, ''), {room_count}, {cost},
             {currency}, {sar}, {usd}, {eur}, {to_sar}, {to_usd}, {to_eur}, FALSE, now(), now()
         FROM own_portal.booking_lines WHERE booking_id = {booking_id}
         RETURNING id"
    )
    .scalar()
    .await
}

/// Takes a line out of the booking. The supplier is told nothing. `false` when the booking has no such line.
pub async fn cancel(tx: &mut Transaction<'_>, booking_id: &str, line_id: i64) -> Result<bool> {
    let updated = db::query!(
        tx,
        "UPDATE own_portal.booking_lines SET status = 'CANCELLED', is_active = FALSE, updated_at = now()
         WHERE id = {line_id} AND booking_id = {booking_id}"
    )
    .update()
    .await?;
    Ok(updated > 0)
}

pub async fn write_confirmation_number(tx: &mut Transaction<'_>, line_id: i64, number: &str) -> Result<()> {
    db::query!(
        tx,
        "UPDATE own_portal.booking_lines SET hcn = nullif(btrim({number}), ''), updated_at = now()
         WHERE id = {line_id}"
    )
    .update()
    .await?;
    Ok(())
}
