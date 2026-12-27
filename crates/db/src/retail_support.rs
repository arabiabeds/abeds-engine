//! `own_portal.retail_support_*`: what users of the retail site ask our assistant, and the tickets our staff gets from
//! them.
//!
//! A conversation and a ticket belong to the user alone. Nobody else at the agency sees them.
//!
//! The columns that begin with `sf_` belong to the Case our staff works with: see [`crate::retail_cases`].

use jiff::Timestamp;
use laravel::Result;
use laravel::db;
use serde::Serialize;

const MAX_PAGE: i64 = 100;
const USUAL_PAGE: i64 = 50;

#[derive(Clone, Debug, db::FromRow)]
pub struct Conversation {
    pub id: i64,
    /// The ticket it became.
    pub ticket_id: Option<i64>,
}

#[derive(Clone, Debug, db::FromRow)]
pub struct Message {
    pub id: i64,
    /// [`USER`] or [`ASSISTANT`].
    pub role: String,
    pub body: String,
    /// What the assistant offered to do, as JSON.
    pub actions: Option<String>,
    pub created_at: Timestamp,
}

pub const USER: &str = "user";
pub const ASSISTANT: &str = "assistant";

#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Ticket {
    pub id: i64,
    pub conversation_id: Option<i64>,
    pub agency_id: i64,
    pub agency_name: String,
    pub user_id: i64,
    pub user_name: String,
    pub booking_id: Option<i64>,
    pub itinerary_id: Option<String>,
    pub subject: String,
    pub message: String,
    pub status: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Comment {
    pub id: i64,
    pub ticket_id: i64,
    pub author: String,
    pub body: String,
    /// Our staff wrote it in the Case.
    pub from_operations: bool,
    pub created_at: Timestamp,
}

pub async fn start_conversation(user_id: i64, agency_id: i64) -> Result<i64> {
    let id = db::query!(
        "INSERT INTO own_portal.retail_support_conversations (user_id, agency_id)
         VALUES ({user_id}, {agency_id}) RETURNING id"
    );
    let id = id.insert_returning_id().await?;
    id.ok_or_else(|| laravel::Error::msg("a new conversation has no id"))
}

pub async fn conversation_of(user_id: i64, id: i64) -> Result<Option<Conversation>> {
    db::query!(
        "SELECT c.id, t.id AS ticket_id FROM own_portal.retail_support_conversations c
         LEFT JOIN own_portal.retail_support_tickets t ON t.conversation_id = c.id
         WHERE c.id = {id} AND c.user_id = {user_id}"
    )
    .select_one_as()
    .await
}

/// The last `most` messages, the oldest first.
pub async fn messages(conversation_id: i64, most: i64) -> Result<Vec<Message>> {
    db::query!(
        "SELECT id, role, body, actions::text AS actions, created_at FROM (
             SELECT * FROM own_portal.retail_support_messages WHERE conversation_id = {conversation_id}
             ORDER BY id DESC LIMIT {most}) last
         ORDER BY id"
    )
    .select_as()
    .await
}

/// Adds what the user said, or what the assistant answered them, and returns its id. `actions` is JSON.
pub async fn say(conversation_id: i64, user_id: i64, role: &str, body: &str, actions: Option<&str>) -> Result<i64> {
    let id = db::query!(
        "WITH conversation AS (
             UPDATE own_portal.retail_support_conversations SET updated_at = now()
             WHERE id = {conversation_id} RETURNING id)
         INSERT INTO own_portal.retail_support_messages (conversation_id, user_id, role, body, actions)
         SELECT id, {user_id}, {role}, {body}, {actions}::text::jsonb FROM conversation RETURNING id"
    );
    let id = id.insert_returning_id().await?;
    id.ok_or_else(|| laravel::Error::msg("the conversation is gone"))
}

/// How many messages the user wrote to the assistant within the last hour.
pub async fn asked_lately(user_id: i64) -> Result<i64> {
    let count = db::query!(
        "SELECT count(*) FROM own_portal.retail_support_messages
         WHERE user_id = {user_id} AND role = 'user' AND created_at >= now() - interval '1 hour'"
    );
    Ok(count.scalar::<i64>().await?.unwrap_or_default())
}

/// The fields are those of [`Ticket`].
#[derive(Clone, Copy, Debug)]
pub struct NewTicket<'a> {
    pub conversation_id: Option<i64>,
    pub agency_id: i64,
    pub user_id: i64,
    pub booking_id: Option<i64>,
    pub subject: &'a str,
    pub message: &'a str,
    /// The conversation as text, for our staff.
    pub transcript: &'a str,
}

/// Opens a ticket and returns its id. `None` when the conversation has become one meanwhile.
pub async fn open_ticket(ticket: NewTicket<'_>) -> Result<Option<i64>> {
    let NewTicket {
        conversation_id,
        agency_id,
        user_id,
        booking_id,
        subject,
        message,
        transcript,
    } = ticket;
    db::query!(
        "INSERT INTO own_portal.retail_support_tickets
             (conversation_id, agency_id, user_id, booking_id, subject, message, transcript)
         VALUES ({conversation_id}, {agency_id}, {user_id}, {booking_id}, {subject}, {message}, {transcript})
         ON CONFLICT (conversation_id) DO NOTHING RETURNING id"
    )
    .insert_returning_id()
    .await
}

// A macro, because `concat!` takes literals only.
macro_rules! select_tickets {
    () => {
        "SELECT t.id, t.conversation_id, t.agency_id, a.name AS agency_name, t.user_id, u.full_name AS user_name,
             t.booking_id, b.itinerary_id, t.subject, t.message, t.status, t.created_at, t.updated_at
         FROM own_portal.retail_support_tickets t
         JOIN own_portal.retail_agencies a ON a.id = t.agency_id
         JOIN own_portal.retail_users u ON u.id = t.user_id
         LEFT JOIN own_portal.retail_bookings b ON b.id = t.booking_id
         WHERE t.user_id = $1 "
    };
}

pub async fn ticket_of(user_id: i64, id: i64) -> Result<Option<Ticket>> {
    db::default_connection()?
        .query(concat!(select_tickets!(), "AND t.id = $2"))
        .bind(user_id)
        .bind(id)
        .select_one_as()
        .await
}

/// A ticket as our staff reads it.
#[derive(Clone, Debug, db::FromRow)]
pub struct StaffTicket {
    pub id: i64,
    pub agency_id: i64,
    pub agency_name: String,
    pub user_name: String,
    pub user_email: String,
    pub itinerary_id: Option<String>,
    pub subject: String,
    pub message: String,
    pub transcript: String,
}

pub async fn ticket_for_staff(id: i64) -> Result<Option<StaffTicket>> {
    db::query!(
        "SELECT t.id, t.agency_id, a.name AS agency_name, u.full_name AS user_name, u.email AS user_email,
             b.itinerary_id, t.subject, t.message, t.transcript
         FROM own_portal.retail_support_tickets t
         JOIN own_portal.retail_agencies a ON a.id = t.agency_id
         JOIN own_portal.retail_users u ON u.id = t.user_id
         LEFT JOIN own_portal.retail_bookings b ON b.id = t.booking_id
         WHERE t.id = {id}"
    )
    .select_one_as()
    .await
}

/// One page of the user's tickets, the newest first, and how many there are.
pub async fn tickets_of(user_id: i64, limit: i64, offset: i64) -> Result<(i64, Vec<Ticket>)> {
    let total = db::query!("SELECT count(*) FROM own_portal.retail_support_tickets WHERE user_id = {user_id}");
    let total = total.scalar::<i64>().await?.unwrap_or_default();
    let limit = if (1..=MAX_PAGE).contains(&limit) {
        limit
    } else {
        USUAL_PAGE
    };
    let tickets = db::default_connection()?
        .query(concat!(select_tickets!(), "ORDER BY t.id DESC LIMIT $2 OFFSET $3"))
        .bind(user_id)
        .bind(limit)
        .bind(offset.max(0))
        .select_as()
        .await?;
    Ok((total, tickets))
}

/// The oldest comment first.
pub async fn comments(ticket_id: i64) -> Result<Vec<Comment>> {
    db::query!(
        "SELECT id, ticket_id, author, body, from_operations, created_at
         FROM own_portal.retail_support_ticket_messages WHERE ticket_id = {ticket_id} ORDER BY id LIMIT 200"
    )
    .select_as()
    .await
}

/// Adds what the user says. `false` when the ticket is closed.
pub async fn comment(ticket_id: i64, user_id: i64, author: &str, body: &str) -> Result<bool> {
    let added = db::query!(
        "WITH ticket AS (
             UPDATE own_portal.retail_support_tickets SET updated_at = now()
             WHERE id = {ticket_id} AND status NOT IN ('resolved', 'rejected') RETURNING id)
         INSERT INTO own_portal.retail_support_ticket_messages (ticket_id, user_id, author, body)
         SELECT id, {user_id}, {author}, {body} FROM ticket"
    );
    Ok(added.insert().await?.rows_affected() > 0)
}
