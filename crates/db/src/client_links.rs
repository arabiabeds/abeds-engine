//! `own_portal.client_retail_links` and `client_retail_link_events`: an API client and a root agency that are the same
//! customer, and the journal of every link.
//!
//! A link says whose limit the bookings of the agency take. With `client` both sell on the client's one limit, and what
//! the agency owes counts there. With `retail_ledger` each has its own.
//!
//! Whoever changes a link takes the locks in the order [`credit`](crate::credit) describes: the client, then the agency,
//! and the link last.

use std::collections::HashMap;

use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, Transaction};
use serde::Serialize;

use crate::credit::lock_client;

/// The client's limit is the agency's too.
pub const CLIENT: &str = "client";
/// Each has a limit of its own.
pub const RETAIL_LEDGER: &str = "retail_ledger";

/// The client an agency is linked to.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct ClientName {
    pub id: i64,
    pub name: String,
}

#[derive(Clone, Debug, db::FromRow)]
pub struct Link {
    pub client_id: i64,
    pub agency_id: i64,
    pub agency_name: String,
    pub agency_status: String,
    /// [`CLIENT`] or [`RETAIL_LEDGER`].
    pub credit_source: String,
    /// The agency came to a stop with the client, and is to go on with it.
    pub agency_suspended_by_client: bool,
    pub created_by: String,
    pub updated_by: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// What happened to a link. The words are those of the journal.
#[derive(Clone, Copy, Debug)]
pub enum Happened<'a> {
    Linked { to: &'a str },
    SourceChanged { from: &'a str, to: &'a str },
    Unlinked { from: &'a str },
    AgencySuspended,
    AgencyReactivated,
}

/// A line of the journal.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Event {
    pub id: i64,
    pub client_id: i64,
    pub agency_id: i64,
    /// Empty when the agency is gone.
    pub agency_name: String,
    pub event: String,
    pub credit_source_before: Option<String>,
    pub credit_source_after: Option<String>,
    pub actor: String,
    pub created_at: Timestamp,
}

// A macro, so that every lookup shares one list of columns and the statement stays a literal.
macro_rules! select_links {
    ($condition:literal) => {
        concat!(
            "SELECT l.client_id, l.agency_id, a.name AS agency_name, a.status AS agency_status, l.credit_source,
                 l.agency_suspended_by_client, l.created_by, l.updated_by, l.created_at, l.updated_at
             FROM own_portal.client_retail_links l
             JOIN own_portal.clients c ON c.id = l.client_id
             JOIN own_portal.retail_agencies a ON a.id = l.agency_id
             WHERE ",
            $condition
        )
    };
}

/// The client of every linked agency, by the agency's id.
pub async fn clients_by_agency(organization_id: i64) -> Result<HashMap<i64, ClientName>> {
    #[derive(db::FromRow)]
    struct Row {
        agency_id: i64,
        id: i64,
        name: String,
    }
    let rows: Vec<Row> = db::query!(
        "SELECT l.agency_id, c.id, c.name FROM own_portal.client_retail_links l
         JOIN own_portal.clients c ON c.id = l.client_id
         WHERE c.organization_id = {organization_id}"
    )
    .select_as()
    .await?;
    let client = |Row { agency_id, id, name }| (agency_id, ClientName { id, name });
    Ok(rows.into_iter().map(client).collect())
}

/// The client whose limit an agency sells on. What such an agency pays is written down for the client.
pub async fn client_that_pays(organization_id: i64, agency_id: i64) -> Result<Option<i64>> {
    db::query!(
        "SELECT l.client_id FROM own_portal.client_retail_links l
         JOIN own_portal.clients c ON c.id = l.client_id
         WHERE l.agency_id = {agency_id} AND l.credit_source = {CLIENT} AND c.organization_id = {organization_id}"
    )
    .scalar()
    .await
}

/// Every link of an organization, by the client's id.
pub async fn by_client(organization_id: i64) -> Result<HashMap<i64, Link>> {
    let links: Vec<Link> = db::default_connection()?
        .query(select_links!("c.organization_id = $1"))
        .bind(organization_id)
        .select_as()
        .await?;
    Ok(links.into_iter().map(|link| (link.client_id, link)).collect())
}

pub async fn of_client(client_id: i64) -> Result<Option<Link>> {
    db::default_connection()?
        .query(select_links!("l.client_id = $1"))
        .bind(client_id)
        .select_one_as()
        .await
}

/// Takes the locks of the client, and answers with its status. `None` when the organization has no such client.
///
/// Its link cannot change until the transaction ends, because everybody who changes one comes through here.
pub async fn lock(tx: &mut Transaction<'_>, organization_id: i64, client_id: i64) -> Result<Option<String>> {
    lock_client(tx, client_id).await?;
    db::query!(
        tx,
        "SELECT status FROM own_portal.clients WHERE id = {client_id} AND organization_id = {organization_id} FOR UPDATE"
    )
    .scalar()
    .await
}

/// The link of a client that is [locked](lock).
pub async fn locked(tx: &mut Transaction<'_>, client_id: i64) -> Result<Option<Link>> {
    tx.query(select_links!("l.client_id = $1"))
        .bind(client_id)
        .select_one_as()
        .await
}

/// The client an agency is linked to. The agency must be locked.
pub async fn client_of(tx: &mut Transaction<'_>, agency_id: i64) -> Result<Option<i64>> {
    db::query!(
        tx,
        "SELECT client_id FROM own_portal.client_retail_links WHERE agency_id = {agency_id}"
    )
    .scalar()
    .await
}

pub async fn create(
    tx: &mut Transaction<'_>,
    client_id: i64,
    agency_id: i64,
    credit_source: &str,
    actor: &str,
) -> Result<()> {
    db::query!(
        tx,
        "INSERT INTO own_portal.client_retail_links (client_id, agency_id, credit_source, created_by, updated_by)
         VALUES ({client_id}, {agency_id}, {credit_source}, {actor}, {actor})"
    )
    .insert()
    .await?;
    Ok(())
}

pub async fn change_source(tx: &mut Transaction<'_>, client_id: i64, credit_source: &str, actor: &str) -> Result<()> {
    db::query!(
        tx,
        "UPDATE own_portal.client_retail_links
         SET credit_source = {credit_source}, updated_by = {actor}, updated_at = now() WHERE client_id = {client_id}"
    )
    .update()
    .await?;
    Ok(())
}

pub async fn delete(tx: &mut Transaction<'_>, client_id: i64) -> Result<()> {
    db::query!(
        tx,
        "DELETE FROM own_portal.client_retail_links WHERE client_id = {client_id}"
    )
    .delete()
    .await?;
    Ok(())
}

/// Notes whether the agency came to a stop with its client.
pub async fn note_suspension(tx: &mut Transaction<'_>, client_id: i64, by_client: bool) -> Result<()> {
    db::query!(
        tx,
        "UPDATE own_portal.client_retail_links SET agency_suspended_by_client = {by_client}, updated_at = now()
         WHERE client_id = {client_id}"
    )
    .update()
    .await?;
    Ok(())
}

/// Adds a line to the journal, in the transaction of what it tells.
pub async fn note(
    tx: &mut Transaction<'_>,
    organization_id: i64,
    (client_id, agency_id): (i64, i64),
    happened: Happened<'_>,
    actor: &str,
) -> Result<()> {
    let (event, before, after) = match happened {
        Happened::Linked { to } => ("linked", None, Some(to)),
        Happened::SourceChanged { from, to } => ("credit_source_changed", Some(from), Some(to)),
        Happened::Unlinked { from } => ("unlinked", Some(from), None),
        Happened::AgencySuspended => ("agency_suspended_by_client", None, None),
        Happened::AgencyReactivated => ("agency_reactivated_by_client", None, None),
    };
    db::query!(
        tx,
        "INSERT INTO own_portal.client_retail_link_events
             (organization_id, client_id, agency_id, event, credit_source_before, credit_source_after, actor)
         VALUES ({organization_id}, {client_id}, {agency_id}, {event}, {before}, {after}, {actor})"
    )
    .insert()
    .await?;
    Ok(())
}

/// The journal of a client, the newest first and at most `most` lines of it, and how many there are in all.
pub async fn events(organization_id: i64, client_id: i64, most: i64) -> Result<(i64, Vec<Event>)> {
    let total = db::query!(
        "SELECT count(*) FROM own_portal.client_retail_link_events
         WHERE organization_id = {organization_id} AND client_id = {client_id}"
    );
    let total = total.scalar().await?.unwrap_or_default();
    let events = db::query!(
        "SELECT e.id, e.client_id, e.agency_id, coalesce(a.name, '') AS agency_name, e.event, e.credit_source_before,
             e.credit_source_after, e.actor, e.created_at
         FROM own_portal.client_retail_link_events e
         LEFT JOIN own_portal.retail_agencies a ON a.id = e.agency_id
         WHERE e.organization_id = {organization_id} AND e.client_id = {client_id}
         ORDER BY e.created_at DESC, e.id DESC LIMIT {most}"
    );
    Ok((total, events.select_as().await?))
}
