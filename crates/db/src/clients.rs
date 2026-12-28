//! `own_portal.clients` and `client_payments`: who buys through the partner API, how much they may owe us, and what they
//! paid.
//!
//! All money here is in USD: a booking is stored with what it costs its client in USD, so nothing is converted. What is
//! used of a limit is read the way [`credit`](crate::credit) reads it when a booking is made. The pages of our staff and
//! that check can therefore never disagree.

use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, Transaction};
use serde::Serialize;

use crate::Money;
use crate::credit::{ClientCredit, position, retail_outstanding};

#[derive(Clone, Debug)]
pub struct Client {
    pub organization_id: i64,
    pub name: String,
    /// The key it signs its requests with, and what its bookings are stored under. Empty while it has none.
    pub api_key: String,
    /// Where it sells, ISO 3166-1 alpha-2. Clients from before it was asked for have none.
    pub country_code: Option<String>,
    pub notes: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    /// Its id, its status and where it stands.
    pub credit: ClientCredit,
    /// A linked agency sells on the same limit.
    pub shares_limit: bool,
}

/// A client to be added, checked.
#[derive(Debug)]
pub struct NewClient {
    pub organization_id: i64,
    pub name: String,
    pub api_key: String,
    pub credit_limit_usd: Option<f64>,
    pub country_code: String,
    pub notes: String,
}

/// What is `None` stays as it is. The limit is the exception: `None` takes it away.
#[derive(Debug, Default)]
pub struct ClientChange {
    pub name: Option<String>,
    /// An empty one takes the key away.
    pub api_key: Option<String>,
    pub credit_limit_usd: Option<f64>,
    pub country_code: Option<String>,
    pub status: Option<String>,
    pub notes: Option<String>,
}

#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Payment {
    pub id: i64,
    pub client_id: i64,
    pub amount_usd: f64,
    pub reference: String,
    pub note: String,
    /// What it was for, `api` or `website`. No figure depends on it.
    pub channel: Option<String>,
    pub recorded_by: String,
    pub created_at: Timestamp,
}

#[derive(Debug)]
pub struct NewPayment {
    pub amount_usd: f64,
    pub reference: String,
    pub note: String,
    pub channel: Option<String>,
}

// A macro, so that both lookups share one list of columns and the statement stays a literal.
macro_rules! select_clients {
    ($condition:literal) => {
        concat!(
            "SELECT c.organization_id, c.name, coalesce(c.api_key, '') AS api_key, c.country_code,
                 coalesce(c.notes, '') AS notes, c.created_at, c.updated_at,
                 EXISTS (SELECT 1 FROM own_portal.client_retail_links l
                     WHERE l.client_id = c.id AND l.credit_source = 'client') AS shares_limit, ",
            position!(),
            " FROM own_portal.clients c WHERE ",
            $condition
        )
    };
}

#[derive(db::FromRow)]
struct Row {
    organization_id: i64,
    name: String,
    api_key: String,
    country_code: Option<String>,
    notes: String,
    created_at: Timestamp,
    updated_at: Timestamp,
    shares_limit: bool,
    client_id: i64,
    status: String,
    limit_usd: Option<f64>,
    paid_usd: f64,
    booked_usd: f64,
    web_usd: f64,
}

impl From<Row> for Client {
    fn from(row: Row) -> Self {
        Self {
            organization_id: row.organization_id,
            name: row.name,
            api_key: row.api_key,
            country_code: row.country_code,
            notes: row.notes,
            created_at: row.created_at,
            updated_at: row.updated_at,
            credit: ClientCredit {
                client_id: row.client_id,
                status: row.status,
                limit_usd: row.limit_usd,
                paid_usd: row.paid_usd,
                booked_usd: row.booked_usd,
                web_usd: row.web_usd,
            },
            shares_limit: row.shares_limit,
        }
    }
}

/// The clients of an organization, by name.
pub async fn of_organization(organization_id: i64) -> Result<Vec<Client>> {
    let rows: Vec<Row> = db::default_connection()?
        .query(select_clients!("c.organization_id = $1 ORDER BY c.name"))
        .bind(organization_id)
        .select_as()
        .await?;
    Ok(rows.into_iter().map(Client::from).collect())
}

pub async fn find(organization_id: i64, id: i64) -> Result<Option<Client>> {
    let row: Option<Row> = db::default_connection()?
        .query(select_clients!("c.organization_id = $1 AND c.id = $2"))
        .bind(organization_id)
        .bind(id)
        .select_one_as()
        .await?;
    Ok(row.map(Client::from))
}

/// Adds a client and returns its id. A name or a key that another client has is a unique violation.
pub async fn create(client: &NewClient, actor: &str) -> Result<i64> {
    let NewClient {
        organization_id,
        name,
        api_key,
        credit_limit_usd,
        country_code,
        notes,
    } = client;
    let limit = credit_limit_usd.map(Money);
    let id = db::query!(
        "INSERT INTO own_portal.clients
             (organization_id, name, api_key, credit_limit_usd, notes, created_by, updated_by, country_code)
         VALUES ({organization_id}, {name}, nullif(btrim({api_key}), ''), {limit}, nullif({notes}, ''), {actor}, {actor},
             {country_code})
         RETURNING id"
    );
    let id = id.insert_returning_id().await?;
    id.ok_or_else(|| laravel::Error::msg("a new client has no id"))
}

/// Changes a client that is [locked](crate::client_links::lock).
pub async fn update(tx: &mut Transaction<'_>, id: i64, change: &ClientChange, actor: &str) -> Result<()> {
    let ClientChange {
        name,
        api_key,
        credit_limit_usd,
        country_code,
        status,
        notes,
    } = change;
    let limit = credit_limit_usd.map(Money);
    db::query!(
        tx,
        "UPDATE own_portal.clients
         SET name = coalesce({name}, name),
             api_key = CASE WHEN {api_key}::text IS NULL THEN api_key ELSE nullif(btrim({api_key}::text), '') END,
             credit_limit_usd = {limit}, country_code = coalesce({country_code}, country_code),
             status = coalesce({status}, status),
             notes = CASE WHEN {notes}::text IS NULL THEN notes ELSE nullif({notes}::text, '') END,
             updated_by = {actor}, updated_at = now()
         WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(())
}

/// What a client paid, the newest first and at most `most` of it.
pub async fn payments(client_id: i64, most: i64) -> Result<Vec<Payment>> {
    db::query!(
        "SELECT id, client_id, amount_usd::float8 AS amount_usd, coalesce(reference, '') AS reference,
             coalesce(note, '') AS note, channel, recorded_by, created_at
         FROM own_portal.client_payments WHERE client_id = {client_id} ORDER BY created_at DESC, id DESC LIMIT {most}"
    )
    .select_as()
    .await
}

/// Notes a payment, which the client can spend at once.
pub async fn add_payment(
    tx: &mut Transaction<'_>,
    client_id: i64,
    payment: &NewPayment,
    actor: &str,
) -> Result<Payment> {
    let NewPayment {
        amount_usd,
        reference,
        note,
        channel,
    } = payment;
    let amount = Money(*amount_usd);
    let payment = db::query!(
        tx,
        "INSERT INTO own_portal.client_payments (client_id, amount_usd, reference, note, channel, recorded_by)
         VALUES ({client_id}, {amount}, nullif({reference}, ''), nullif({note}, ''), {channel}, {actor})
         RETURNING id, client_id, amount_usd::float8 AS amount_usd, coalesce(reference, '') AS reference,
             coalesce(note, '') AS note, channel, recorded_by, created_at"
    );
    let payment: Option<Payment> = payment.select_one_as().await?;
    payment.ok_or_else(|| laravel::Error::msg("a new payment was not returned"))
}
