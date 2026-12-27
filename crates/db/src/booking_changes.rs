//! `own_portal.booking_changes`: which booking replaced which.
//!
//! A client changes a booking by booking the new stay and giving the old one up. One row ties the two
//! together. It is written before anything is booked, so that a change that breaks off in the middle is
//! there to be settled, and so that a booking is replaced once.

use abeds_foundation::json::whole_seconds;
use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, Transaction};
use serde::Serialize;

use crate::Money;
use crate::text_array::TextArray;

/// Columns of a [`Change`]. A macro, because `concat!` takes literals only.
macro_rules! columns {
    () => {
        "change_id, kind, status, old_itinerary_id, coalesce(new_itinerary_id, '') AS new_itinerary_id,
         old_total::float8 AS old_total, coalesce(old_currency, '') AS old_currency,
         new_total::float8 AS new_total, coalesce(new_currency, '') AS new_currency,
         refund_amount::float8 AS refund, penalty_amount::float8 AS penalty, created_at, completed_at"
    };
}

#[derive(Clone, Debug, PartialEq, db::FromRow)]
pub struct Change {
    pub change_id: String,
    pub kind: String,
    /// A [`Status`], or `in_progress`.
    pub status: String,
    pub old_itinerary_id: String,
    /// Empty until the new stay is booked.
    pub new_itinerary_id: String,
    pub old_total: Option<f64>,
    pub old_currency: String,
    pub new_total: Option<f64>,
    pub new_currency: String,
    /// What the old booking gave back and what it cost, once it was cancelled.
    pub refund: Option<f64>,
    pub penalty: Option<f64>,
    pub created_at: Timestamp,
    pub completed_at: Option<Timestamp>,
}

/// How a change stands once it is no longer being made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// The new stay is booked and the old booking cancelled.
    Completed,
    /// The hotel has to confirm the new stay first. The old booking is cancelled after that.
    AwaitingConfirmation,
    /// The new stay is booked, and the old booking is not known to be cancelled.
    OldCancelUnknown,
    /// There is no new stay. The old booking is as it was.
    Failed,
}

impl Status {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::AwaitingConfirmation => "awaiting_new_confirmation",
            Self::OldCancelUnknown => "new_booked_old_cancel_unknown",
            Self::Failed => "failed",
        }
    }
}

/// A change that is about to be made.
#[derive(Clone, Copy, Debug)]
pub struct NewChange<'a> {
    pub change_id: &'a str,
    pub client_id: Option<&'a str>,
    pub old_itinerary_id: &'a str,
    pub old_total: f64,
    pub old_currency: &'a str,
    /// `None` when the new stay is priced later: see [`set_new_price`].
    pub new_total: Option<f64>,
    pub new_currency: &'a str,
    pub session_id: Option<&'a str>,
}

/// What came of a change.
#[derive(Clone, Copy, Debug)]
pub struct Ending<'a> {
    pub status: Status,
    pub new_itinerary_id: Option<&'a str>,
    pub refund: Option<f64>,
    pub penalty: Option<f64>,
    /// For our operations: why it failed, or why the old booking was not cancelled.
    pub error: &'a str,
}

/// Writes the change down. `false` when the old booking has one already that did not fail.
pub async fn start(tx: &mut Transaction<'_>, change: &NewChange<'_>) -> Result<bool> {
    let NewChange {
        change_id,
        client_id,
        old_itinerary_id,
        old_currency,
        new_currency,
        session_id,
        ..
    } = *change;
    let (old_total, new_total) = (Money(change.old_total), change.new_total.map(Money));
    let written = db::query!(
        tx,
        "INSERT INTO own_portal.booking_changes
             (change_id, client_id, kind, status, old_itinerary_id, old_total, old_currency, new_total,
              new_currency, session_id)
         VALUES ({change_id}, coalesce({client_id}, ''), 'rebook', 'in_progress', {old_itinerary_id}, {old_total},
             nullif({old_currency}, ''), {new_total}, nullif({new_currency}, ''), {session_id})
         ON CONFLICT DO NOTHING"
    )
    .update()
    .await?;
    Ok(written > 0)
}

/// What the new stay costs, for a change that began before it had a price.
pub async fn set_new_price(tx: &mut Transaction<'_>, change_id: &str, total: f64, currency: &str) -> Result<()> {
    let total = Money(total);
    db::query!(
        tx,
        "UPDATE own_portal.booking_changes SET new_total = {total}, new_currency = nullif({currency}, '')
         WHERE change_id = {change_id} AND status = 'in_progress'"
    )
    .update()
    .await?;
    Ok(())
}

/// Writes down what came of a change. `false` when it is not under way.
pub async fn finish(tx: &mut Transaction<'_>, change_id: &str, ending: &Ending<'_>) -> Result<bool> {
    let Ending {
        new_itinerary_id,
        error,
        ..
    } = *ending;
    let status = ending.status.as_str();
    let is_over = ending.status != Status::AwaitingConfirmation;
    let (refund, penalty) = (ending.refund.map(Money), ending.penalty.map(Money));
    let written = db::query!(
        tx,
        "UPDATE own_portal.booking_changes
         SET status = {status}, new_itinerary_id = {new_itinerary_id}, refund_amount = {refund},
             penalty_amount = {penalty}, error_message = nullif({error}, ''), updated_at = now(),
             completed_at = CASE WHEN {is_over} THEN now() END
         WHERE change_id = {change_id} AND status = 'in_progress'"
    )
    .update()
    .await?;
    Ok(written > 0)
}

/// A change as our operators watch it, whoever made it.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Watched {
    pub change_id: String,
    /// Empty for a change that an operator made.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub client_id: String,
    pub kind: String,
    pub status: String,
    pub old_itinerary_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub new_itinerary_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_total: Option<f64>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub old_currency: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new_total: Option<f64>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub new_currency: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refund_amount: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub penalty_amount: Option<f64>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error_message: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub session_id: String,
    #[serde(serialize_with = "whole_seconds")]
    pub created_at: Timestamp,
    #[serde(serialize_with = "whole_seconds", skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<Timestamp>,
}

/// How many changes of all clients have one of these statuses, or any for an empty list.
pub async fn count(statuses: &[&str]) -> Result<i64> {
    let statuses = TextArray(statuses);
    let count = db::query!(
        "SELECT count(*) FROM own_portal.booking_changes
         WHERE {statuses}::text[] = '{{}}' OR status = ANY({statuses}::text[])"
    );
    Ok(count.scalar().await?.unwrap_or_default())
}

/// The newest first.
pub async fn page(statuses: &[&str], offset: i64, limit: i64) -> Result<Vec<Watched>> {
    let statuses = TextArray(statuses);
    db::query!(
        "SELECT change_id, client_id, kind, status, old_itinerary_id,
             coalesce(new_itinerary_id, '') AS new_itinerary_id, old_total::float8 AS old_total,
             coalesce(old_currency, '') AS old_currency, new_total::float8 AS new_total,
             coalesce(new_currency, '') AS new_currency, refund_amount::float8 AS refund_amount,
             penalty_amount::float8 AS penalty_amount, coalesce(error_message, '') AS error_message,
             coalesce(session_id, '') AS session_id, created_at, completed_at
         FROM own_portal.booking_changes
         WHERE {statuses}::text[] = '{{}}' OR status = ANY({statuses}::text[])
         ORDER BY created_at DESC, change_id OFFSET {offset} LIMIT {limit}"
    )
    .select_as()
    .await
}

/// The changes a booking was the old or the new side of, the oldest first.
pub async fn of_booking(itinerary_id: &str, client_id: Option<&str>) -> Result<Vec<Change>> {
    db::default_connection()?
        .query(concat!(
            "SELECT ",
            columns!(),
            " FROM own_portal.booking_changes
              WHERE (old_itinerary_id = $1 OR new_itinerary_id = $1) AND ($2::text IS NULL OR client_id = $2)
              ORDER BY created_at, change_id"
        ))
        .bind(itinerary_id)
        .bind(client_id)
        .select_as()
        .await
}

/// The change that gives this booking up, unless it failed. It counts for everybody, whoever made it.
pub async fn replacing(itinerary_id: &str) -> Result<Option<Change>> {
    db::default_connection()?
        .query(concat!(
            "SELECT ",
            columns!(),
            " FROM own_portal.booking_changes
              WHERE old_itinerary_id = $1
                AND status IN ('in_progress', 'completed', 'new_booked_old_cancel_unknown',
                               'awaiting_new_confirmation')"
        ))
        .bind(itinerary_id)
        .select_one_as()
        .await
}

/// The change this booking was made for, while the hotel has not confirmed it. The old booking is only
/// cancelled after that.
pub async fn awaiting(itinerary_id: &str, client_id: Option<&str>) -> Result<Option<Change>> {
    db::default_connection()?
        .query(concat!(
            "SELECT ",
            columns!(),
            " FROM own_portal.booking_changes
              WHERE new_itinerary_id = $1 AND status = 'awaiting_new_confirmation'
                AND ($2::text IS NULL OR client_id = $2)
              ORDER BY created_at, change_id LIMIT 1"
        ))
        .bind(itinerary_id)
        .bind(client_id)
        .select_one_as()
        .await
}

/// A change that waited for its new booking, and the wait is over.
#[derive(Clone, Debug, PartialEq, db::FromRow)]
pub struct Decided {
    pub change_id: String,
    /// `None` when an operator made the change.
    pub client_id: Option<String>,
    pub old_itinerary_id: String,
    pub old_booking_id: String,
    pub new_itinerary_id: String,
    pub old_total: Option<f64>,
    /// Empty when there is no such booking.
    pub new_status: String,
}

/// The changes that can be settled, the oldest first. One that still waits is left out here and not only by
/// the caller: many of them would take up `most`, and no other change would ever be settled.
pub async fn decided(most: i64) -> Result<Vec<Decided>> {
    db::query!(
        "SELECT c.change_id, nullif(c.client_id, '') AS client_id, c.old_itinerary_id,
             coalesce(old.booking_id, '') AS old_booking_id,
             coalesce(c.new_itinerary_id, '') AS new_itinerary_id, c.old_total::float8 AS old_total,
             upper(coalesce(new.status, '')) AS new_status
         FROM own_portal.booking_changes c
         LEFT JOIN own_portal.bookings old ON old.itinerary_id = c.old_itinerary_id
         LEFT JOIN own_portal.bookings new ON new.itinerary_id = c.new_itinerary_id
         WHERE c.status = 'awaiting_new_confirmation'
           AND upper(coalesce(new.status, '')) NOT IN ('PENDING', 'BOOKING')
         ORDER BY c.created_at, c.change_id
         LIMIT {most}"
    )
    .select_as()
    .await
}

/// Takes a change that waited, so that nobody else cancels its old booking. `false` when somebody has it.
/// One that is never [finished](finish) after this stays `in_progress`, where our operations find it.
pub async fn claim(tx: &mut Transaction<'_>, change_id: &str) -> Result<bool> {
    let claimed = db::query!(
        tx,
        "UPDATE own_portal.booking_changes SET status = 'in_progress', updated_at = now()
         WHERE change_id = {change_id} AND status = 'awaiting_new_confirmation'"
    )
    .update()
    .await?;
    Ok(claimed > 0)
}

/// Ends a change whose new booking never was confirmed. `false` when it does not wait any more.
pub async fn fail_waiting(tx: &mut Transaction<'_>, change_id: &str, reason: &str) -> Result<bool> {
    let failed = db::query!(
        tx,
        "UPDATE own_portal.booking_changes
         SET status = 'failed', error_message = {reason}, updated_at = now(),
             completed_at = now()
         WHERE change_id = {change_id} AND status = 'awaiting_new_confirmation'"
    )
    .update()
    .await?;
    Ok(failed > 0)
}

/// The neighbours of a booking in the chain of its changes. Empty where there is none.
#[derive(Clone, Debug, Default, PartialEq, Eq, db::FromRow)]
pub struct Links {
    pub replaces: String,
    pub replaced_by: String,
}

/// A change counts once its new booking stands, whatever became of the old one. Only then the client can
/// do something with the itinerary.
pub async fn links_of(itinerary_id: &str, client_id: Option<&str>) -> Result<Links> {
    let links = db::query!(
        "SELECT coalesce((array_agg(old_itinerary_id ORDER BY created_at DESC, change_id DESC)
                          FILTER (WHERE new_itinerary_id = {itinerary_id}))[1], '') AS replaces,
                coalesce((array_agg(new_itinerary_id ORDER BY created_at DESC, change_id DESC)
                          FILTER (WHERE old_itinerary_id = {itinerary_id}))[1], '') AS replaced_by
         FROM own_portal.booking_changes
         WHERE (old_itinerary_id = {itinerary_id} OR new_itinerary_id = {itinerary_id})
           AND ({client_id}::text IS NULL OR client_id = {client_id}) AND new_itinerary_id <> ''
           AND status IN ('completed', 'new_booked_old_cancel_unknown', 'awaiting_new_confirmation')"
    )
    .select_one_as()
    .await?;
    Ok(links.unwrap_or_default())
}
