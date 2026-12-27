//! `own_portal.booking_change_requests`: small wishes for a stay that is booked, such as another guest
//! name.
//!
//! A wish is asked of the supplier online or by e-mail. It stays in progress until the supplier has
//! answered, and an operator settles what came by e-mail.

use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, Transaction};
use serde::Serialize;

use crate::text_array::TextArray;

/// Columns of a [`ChangeRequest`]. A macro, because `concat!` takes literals only.
macro_rules! columns {
    () => {
        "change_request_id, client_id, itinerary_id, coalesce(booking_id, '') AS booking_id, request_type AS kind,
         status, channel, room_index::bigint AS room_index, coalesce(guest_first_name, '') AS guest_first_name,
         coalesce(guest_last_name, '') AS guest_last_name, coalesce(special_request, '') AS special_request,
         coalesce(message, '') AS message, coalesce(resolution_note, '') AS resolution_note, created_at,
         updated_at, resolved_at"
    };
}

/// How a supplier is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Online,
    Email,
}

impl Channel {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Online => "supplier_api",
            Self::Email => "email",
        }
    }
}

/// A request as its client may read it. Who the supplier is and how it was written to is for our own
/// people.
#[derive(Clone, Debug, Default, PartialEq, db::FromRow)]
pub struct ChangeRequest {
    pub change_request_id: String,
    /// Empty for one that an operator made.
    pub client_id: String,
    pub itinerary_id: String,
    pub booking_id: String,
    /// `guest_name`, `special_request` or `other`.
    pub kind: String,
    /// `in_progress`, `finalized` or `rejected`.
    pub status: String,
    pub channel: String,
    /// Counted from 0. `None` for the booking as a whole.
    pub room_index: Option<i64>,
    pub guest_first_name: String,
    pub guest_last_name: String,
    pub special_request: String,
    pub message: String,
    pub resolution_note: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub resolved_at: Option<Timestamp>,
}

/// Writes a request down before the supplier is asked, and returns it with its times.
pub async fn create(
    _: &mut Transaction<'_>,
    request: &ChangeRequest,
    supplier_code: &str,
    session_id: Option<&str>,
) -> Result<ChangeRequest> {
    db::default_connection()?
        .query(concat!(
            "INSERT INTO own_portal.booking_change_requests
                 (change_request_id, client_id, itinerary_id, booking_id, request_type, status, channel, room_index,
                  guest_first_name, guest_last_name, special_request, message, supplier_code, session_id)
             VALUES ($1, $2, $3, nullif($4, ''), $5, 'in_progress', $6, $7, nullif($8, ''), nullif($9, ''),
                 nullif($10, ''), nullif($11, ''), nullif($12, ''), $13)
             RETURNING ",
            columns!()
        ))
        .bind(&request.change_request_id)
        .bind(&request.client_id)
        .bind(&request.itinerary_id)
        .bind(&request.booking_id)
        .bind(&request.kind)
        .bind(&request.channel)
        .bind(request.room_index)
        .bind(&request.guest_first_name)
        .bind(&request.guest_last_name)
        .bind(&request.special_request)
        .bind(&request.message)
        .bind(supplier_code)
        .bind(session_id)
        .select_one_as()
        .await?
        .ok_or_else(|| laravel::Error::msg("a change request was not written"))
}

/// The supplier is asked by e-mail after all. `error` says why it did not work online; empty when it was
/// not tried.
pub async fn send_by_email(tx: &mut Transaction<'_>, change_request_id: &str, error: &str) -> Result<()> {
    let channel = Channel::Email.as_str();
    db::query!(
        tx,
        "UPDATE own_portal.booking_change_requests
         SET channel = {channel}, supplier_error = nullif({error}, ''), updated_at = now()
         WHERE change_request_id = {change_request_id}"
    )
    .update()
    .await?;
    Ok(())
}

/// How a request ended.
#[derive(Clone, Copy, Debug)]
pub struct Settlement<'a> {
    /// `finalized` when the supplier has done what was asked, else `rejected`.
    pub status: &'a str,
    /// The client reads it.
    pub note: &'a str,
    pub by: &'a str,
    /// The way that led there, when it is not the one the request was sent on last.
    pub channel: Option<Channel>,
}

/// Returns the request as it is now, or `None` when it was settled before or never was there.
pub async fn settle(
    _: &mut Transaction<'_>,
    change_request_id: &str,
    settlement: &Settlement<'_>,
) -> Result<Option<ChangeRequest>> {
    db::default_connection()?
        .query(concat!(
            "UPDATE own_portal.booking_change_requests
             SET status = $2, resolution_note = nullif($3, ''), resolved_by = nullif($4, ''), resolved_at = now(),
                 channel = coalesce($5, channel), updated_at = now()
             WHERE change_request_id = $1 AND status = 'in_progress'
             RETURNING ",
            columns!()
        ))
        .bind(change_request_id)
        .bind(settlement.status)
        .bind(settlement.note)
        .bind(settlement.by)
        .bind(settlement.channel.map(Channel::as_str))
        .select_one_as()
        .await
}

/// Writes what a request changed on its booking, and nothing else. Gives the time of the change.
pub async fn apply(tx: &mut Transaction<'_>, request: &ChangeRequest) -> Result<Option<Timestamp>> {
    let ChangeRequest {
        booking_id,
        guest_first_name,
        guest_last_name,
        special_request,
        ..
    } = request;
    db::query!(
        tx,
        "UPDATE own_portal.bookings
         SET customer_first_name = coalesce(nullif({guest_first_name}, ''), customer_first_name),
             customer_last_name = coalesce(nullif({guest_last_name}, ''), customer_last_name),
             special_instructions = coalesce(nullif({special_request}, ''), special_instructions),
             updated_at = now()
         WHERE booking_id = {booking_id} RETURNING updated_at"
    )
    .scalar()
    .await
}

/// What became of the e-mail to the supplier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Delivery {
    /// With the id the mail provider gave it.
    Sent(String),
    /// This deployment sends no mail.
    Skipped(String),
    Failed(String),
}

pub async fn record_email(
    tx: &mut Transaction<'_>,
    change_request_id: &str,
    recipients: &[String],
    delivery: &Delivery,
) -> Result<()> {
    let (status, message_id, error) = match delivery {
        Delivery::Sent(id) => ("sent", id.as_str(), ""),
        Delivery::Skipped(why) => ("skipped", "", why.as_str()),
        Delivery::Failed(why) => ("failed", "", why.as_str()),
    };
    let recipients = TextArray(recipients);
    db::query!(
        tx,
        "UPDATE own_portal.booking_change_requests
         SET email_status = {status}, email_recipients = {recipients}::text[],
             email_message_id = nullif({message_id}, ''), email_error = nullif({error}, ''),
             email_sent_at = CASE WHEN {status} = 'sent' THEN now() ELSE email_sent_at END,
             updated_at = now()
         WHERE change_request_id = {change_request_id}"
    )
    .update()
    .await?;
    Ok(())
}

/// The requests of a booking, the oldest first.
pub async fn of_booking(itinerary_id: &str, client_id: Option<&str>) -> Result<Vec<ChangeRequest>> {
    db::default_connection()?
        .query(concat!(
            "SELECT ",
            columns!(),
            " FROM own_portal.booking_change_requests
              WHERE itinerary_id = $1 AND ($2::text IS NULL OR client_id = $2)
              ORDER BY created_at, change_request_id"
        ))
        .bind(itinerary_id)
        .bind(client_id)
        .select_as()
        .await
}

pub async fn find(
    change_request_id: &str,
    itinerary_id: &str,
    client_id: Option<&str>,
) -> Result<Option<ChangeRequest>> {
    db::default_connection()?
        .query(concat!(
            "SELECT ",
            columns!(),
            " FROM own_portal.booking_change_requests
              WHERE change_request_id = $1 AND itinerary_id = $2 AND ($3::text IS NULL OR client_id = $3)"
        ))
        .bind(change_request_id)
        .bind(itinerary_id)
        .bind(client_id)
        .select_one_as()
        .await
}

/// How the supplier of a booking is asked, and by what it knows the booking.
#[derive(Clone, Debug, Default, PartialEq, db::FromRow)]
pub struct Contact {
    pub supplier_code: String,
    /// The supplier's own numbers for what is still booked.
    pub reservations: String,
    pub hotel_confirmation_number: String,
    pub property_name: String,
    pub address: String,
    /// Where the supplier wants to read such wishes. Empty when it has not said.
    pub email: String,
    /// An operator can switch the online way off for a supplier.
    pub is_online: bool,
}

/// `None` when there is no such booking.
pub async fn contact_of(itinerary_id: &str) -> Result<Option<Contact>> {
    db::query!(
        "SELECT coalesce(line.code, s.code, b.supplier_code, '') AS supplier_code,
             coalesce(line.reservations, '') AS reservations,
             coalesce(nullif(b.hcn, ''), line.hcn, '') AS hotel_confirmation_number,
             coalesce(p.name, b.property_name, '') AS property_name,
             concat_ws(', ', nullif(p.address_line1, ''), nullif(p.city, ''), nullif(p.country_code, '')) AS address,
             coalesce(profile.email, '') AS email, coalesce(profile.is_online, TRUE) AS is_online
         FROM own_portal.bookings b
         LEFT JOIN own_portal.suppliers s ON s.id = b.supplier_id
         LEFT JOIN own_portal.properties p ON p.property_id = b.property_id
         CROSS JOIN LATERAL (
             SELECT (array_agg(l.supplier_code ORDER BY l.line_number DESC)
                     FILTER (WHERE l.supplier_code <> ''))[1] AS code,
                 (array_agg(l.supplier_id ORDER BY l.line_number DESC)
                     FILTER (WHERE l.supplier_id IS NOT NULL))[1] AS supplier_id,
                 (array_agg(l.hcn ORDER BY l.line_number) FILTER (WHERE l.hcn <> ''))[1] AS hcn,
                 string_agg(nullif(l.supplier_ref_id, ''), ', ' ORDER BY l.line_number) AS reservations
             FROM own_portal.booking_lines l
             WHERE l.booking_id = b.booking_id AND l.is_active AND l.status <> 'CANCELLED') line
         LEFT JOIN LATERAL (
             SELECT nullif(btrim(a.configuration->>'change_request_email'), '') AS email,
                 CASE WHEN jsonb_typeof(a.configuration->'change_request_online') = 'boolean'
                      THEN (a.configuration->>'change_request_online')::boolean END AS is_online
             FROM own_portal.supplier_adapter_profiles a
             WHERE a.supplier_id = coalesce(line.supplier_id, b.supplier_id) AND a.enabled
             ORDER BY jsonb_exists(a.configuration, 'change_request_email') DESC, a.id
             LIMIT 1) profile ON TRUE
         WHERE b.itinerary_id = {itinerary_id}"
    )
    .select_one_as()
    .await
}

/// Columns of a [`Queued`].
macro_rules! queued {
    () => {
        "change_request_id, client_id, itinerary_id, coalesce(booking_id, '') AS booking_id, request_type AS type,
         status, channel, room_index::bigint AS room_index, coalesce(guest_first_name, '') AS guest_first_name,
         coalesce(guest_last_name, '') AS guest_last_name, coalesce(special_request, '') AS special_request,
         coalesce(message, '') AS message, coalesce(supplier_code, '') AS supplier_code,
         coalesce(supplier_error, '') AS supplier_error, coalesce(email_status, '') AS email_status,
         to_jsonb(coalesce(email_recipients, '{}')) AS email_recipients,
         coalesce(email_message_id, '') AS email_message_id, coalesce(email_error, '') AS email_error, email_sent_at,
         coalesce(resolution_note, '') AS resolution_note, coalesce(resolved_by, '') AS resolved_by, resolved_at,
         coalesce(session_id, '') AS session_id, created_at, updated_at"
    };
}

/// A request as our operators see it: with the supplier, and with what became of the e-mail to it.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Queued {
    pub change_request_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub client_id: String,
    pub itinerary_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub booking_id: String,
    pub r#type: String,
    pub status: String,
    pub channel: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room_index: Option<i64>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub guest_first_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub guest_last_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub special_request: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub message: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub supplier_code: String,
    /// Why it did not work online.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub supplier_error: String,
    /// `pending`, `sent`, `skipped` or `failed`. Empty when the supplier was asked online.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub email_status: String,
    #[db(json)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub email_recipients: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub email_message_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub email_error: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email_sent_at: Option<Timestamp>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub resolution_note: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub resolved_by: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolved_at: Option<Timestamp>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub session_id: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// How many requests of all clients have this status, or any for an empty one.
pub async fn count(status: &str) -> Result<i64> {
    let count = db::query!("SELECT count(*) FROM own_portal.booking_change_requests WHERE {status} IN ('', status)");
    Ok(count.scalar().await?.unwrap_or_default())
}

/// Those in progress by how long they wait, anything else with the newest first.
pub async fn page(status: &str, offset: i64, limit: i64) -> Result<Vec<Queued>> {
    db::default_connection()?
        .query(concat!(
            "SELECT ",
            queued!(),
            " FROM own_portal.booking_change_requests WHERE $1 IN ('', status)
              ORDER BY CASE WHEN $1 = 'in_progress' THEN created_at END,
                  CASE WHEN $1 = 'in_progress' THEN change_request_id END,
                  created_at DESC, change_request_id DESC
              OFFSET $2 LIMIT $3"
        ))
        .bind(status)
        .bind(offset)
        .bind(limit)
        .select_as()
        .await
}

pub async fn queued(change_request_id: &str) -> Result<Option<Queued>> {
    db::default_connection()?
        .query(concat!(
            "SELECT ",
            queued!(),
            " FROM own_portal.booking_change_requests WHERE change_request_id = $1"
        ))
        .bind(change_request_id)
        .select_one_as()
        .await
}
