//! `own_portal.retail_ledger` and `retail_commissions_payable`: what an agency owes the one above it, and what we
//! owe agencies for card payments.
//!
//! The ledger is only ever added to; a trigger refuses everything else, and a mistake is corrected with another
//! row. A positive amount is owed, a negative one was paid or given back. All rows of an agency are in its credit
//! currency, because their sum is what it owes.

use std::collections::BTreeMap;

use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, Transaction};
use serde::Serialize;

use crate::Money;

/// The most rows of a ledger that are answered at a time, and how many when nobody says.
const LEDGER_PAGE: (i64, i64) = (500, 100);
const COMMISSION_PAGE: (i64, i64) = (200, 50);

/// A payment the agency made. The column has more kinds, all of which come from bookings.
const PAYMENT: &str = "payment";

#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Entry {
    pub id: i64,
    pub agency_id: i64,
    pub booking_id: Option<i64>,
    pub kind: String,
    pub amount: f64,
    pub currency: String,
    pub note: String,
    pub created_by: String,
    pub created_at: Timestamp,
}

/// The ledger of an agency, the newest first, with the number of all its rows.
pub async fn entries(agency_id: i64, limit: i64, offset: i64) -> Result<(i64, Vec<Entry>)> {
    let (limit, offset) = page(limit, offset, LEDGER_PAGE);
    let total = db::query!("SELECT count(*) FROM own_portal.retail_ledger WHERE agency_id = {agency_id}")
        .scalar()
        .await?;
    let entries = db::query!(
        "SELECT id, agency_id, booking_id, kind, amount::float8 AS amount, currency, note, created_by, created_at
         FROM own_portal.retail_ledger WHERE agency_id = {agency_id}
         ORDER BY created_at DESC, id DESC LIMIT {limit} OFFSET {offset}"
    )
    .select_as()
    .await?;
    Ok((total.unwrap_or_default(), entries))
}

/// What an agency owes by its own ledger, in its credit currency. Negative when it paid in advance. An agency that sells
/// on the limit of an API client has a ledger too.
pub async fn outstanding(agency_id: i64) -> Result<f64> {
    let owed = db::query!(
        "SELECT coalesce(sum(amount), 0)::float8 FROM own_portal.retail_ledger WHERE agency_id = {agency_id}"
    );
    Ok(owed.scalar().await?.unwrap_or_default())
}

/// The ledger of an agency, the oldest row first and at most `most` of them. Rows of the same moment come in the order in
/// which they were written.
pub async fn history(agency_id: i64, most: u64) -> Result<Vec<Entry>> {
    let most = most.cast_signed();
    db::query!(
        "SELECT id, agency_id, booking_id, kind, amount::float8 AS amount, currency, note, created_by, created_at
         FROM own_portal.retail_ledger WHERE agency_id = {agency_id} ORDER BY created_at, id LIMIT {most}"
    )
    .select_as()
    .await
}

/// A page the caller asked for. One that is no page, or more than the most, is the usual one.
fn page(limit: i64, offset: i64, (most, usual): (i64, i64)) -> (i64, i64) {
    let limit = if (1..=most).contains(&limit) { limit } else { usual };
    (limit, offset.max(0))
}

/// Adds a payment of so much, in the agency's credit currency. The agency's row must be locked, so that the
/// currency stays what it is.
pub async fn add_payment(
    tx: &mut Transaction<'_>,
    agency_id: i64,
    paid: f64,
    currency: &str,
    note: &str,
    actor: &str,
) -> Result<Entry> {
    let amount = Money(-paid);
    let entry = db::query!(
        tx,
        "INSERT INTO own_portal.retail_ledger (agency_id, kind, amount, currency, note, created_by)
         VALUES ({agency_id}, {PAYMENT}, {amount}, {currency}, {note}, {actor})
         RETURNING id, agency_id, booking_id, kind, amount::float8 AS amount, currency, note, created_by, created_at"
    );
    let entry: Option<Entry> = entry.select_one_as().await?;
    entry.ok_or_else(|| laravel::Error::msg("a new row of the ledger was not returned"))
}

/// Whether the ledger has a row in another currency. Rows are history, so they count when they add up to nothing.
pub async fn has_other_currency(tx: &mut Transaction<'_>, agency_id: i64, currency: &str) -> Result<bool> {
    let has_one = db::query!(
        tx,
        "SELECT EXISTS (SELECT 1 FROM own_portal.retail_ledger
                        WHERE agency_id = {agency_id} AND upper(currency) <> upper({currency}))"
    );
    Ok(has_one.scalar::<bool>().await? == Some(true))
}

/// What we owe an agency for one booking its customer paid us by card.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Commission {
    pub id: i64,
    pub agency_id: i64,
    pub agency_name: String,
    pub booking_id: i64,
    pub hotel_name: String,
    pub checkin: String,
    pub booking_status: String,
    pub amount: f64,
    /// What a cancellation took back.
    pub reversed_amount: f64,
    pub payable: f64,
    pub currency: String,
    pub created_at: Timestamp,
}

/// Takes back as much of the commission of a booking as `share` (0 to 1) of its card payment, which is everything the
/// cards got back by now. It never gives any of it out again.
pub async fn reverse_commission(tx: &mut Transaction<'_>, booking_id: i64, share: f64) -> Result<()> {
    let share = Money(share.min(1.0));
    db::query!(
        tx,
        "UPDATE own_portal.retail_commissions_payable
         SET reversed_amount = greatest(reversed_amount, least(amount, round(amount * {share}::numeric, 2))),
             updated_at = now()
         WHERE booking_id = {booking_id}"
    )
    .update()
    .await?;
    Ok(())
}

/// The commissions of an agency and everything below it.
#[derive(Clone, Debug, Serialize)]
pub struct Commissions {
    pub total: i64,
    /// What is still owed for all of them, by currency.
    pub payable: BTreeMap<String, f64>,
    /// One page, the newest first.
    pub commissions: Vec<Commission>,
}

pub async fn commissions(above: i64, limit: i64, offset: i64) -> Result<Commissions> {
    #[derive(db::FromRow)]
    struct Sum {
        currency: String,
        payable: f64,
        count: i64,
    }
    let (limit, offset) = page(limit, offset, COMMISSION_PAGE);
    let sums: Vec<Sum> = db::query!(
        "SELECT p.currency, sum(p.amount - p.reversed_amount)::float8 AS payable, count(*) AS count
         FROM own_portal.retail_commissions_payable p
         JOIN own_portal.retail_agency_closure c ON c.descendant_id = p.agency_id AND c.ancestor_id = {above}
         GROUP BY p.currency"
    )
    .select_as()
    .await?;
    let commissions = db::query!(
        "SELECT p.id, p.agency_id, a.name AS agency_name, p.booking_id, b.hotel_name,
             to_char(b.checkin, 'YYYY-MM-DD') AS checkin, b.status AS booking_status, p.amount::float8 AS amount,
             p.reversed_amount::float8 AS reversed_amount, (p.amount - p.reversed_amount)::float8 AS payable,
             p.currency, p.created_at
         FROM own_portal.retail_commissions_payable p
         JOIN own_portal.retail_agency_closure c ON c.descendant_id = p.agency_id AND c.ancestor_id = {above}
         JOIN own_portal.retail_agencies a ON a.id = p.agency_id
         JOIN own_portal.retail_bookings b ON b.id = p.booking_id
         ORDER BY p.created_at DESC, p.id DESC LIMIT {limit} OFFSET {offset}"
    )
    .select_as()
    .await?;
    Ok(Commissions {
        total: sums.iter().map(|sum| sum.count).sum(),
        payable: sums.into_iter().map(|sum| (sum.currency, sum.payable)).collect(),
        commissions,
    })
}
