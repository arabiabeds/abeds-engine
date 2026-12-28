//! `own_portal.retail_agencies` and `retail_agency_closure`: the agencies of the retail site, and which one is
//! below which.
//!
//! The closure table has a row for every pair of an agency and one above it, itself at depth 0. So everything
//! below an agency, and whether one is, is a single lookup however deep the tree is. An agency never moves to
//! another parent.

use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, Transaction};
use serde::Serialize;

use crate::Money;

#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Agency {
    pub id: i64,
    pub organization_id: i64,
    /// `None` for a root, which is a customer of ours and not of another agency.
    pub parent_id: Option<i64>,
    pub name: String,
    pub contact_email: String,
    pub contact_phone: String,
    pub default_language: String,
    pub default_currency: String,
    /// What the parent earns on this agency. `None` for a root that has our general markup.
    pub commission_percent: Option<f64>,
    /// Where it sells. `None` when it sells where the nearest agency above it does.
    pub country_code: Option<String>,
    /// `deduct_at_payment` or `invoice_refund`: when it gets its own markup of a card payment.
    pub card_commission_mode: String,
    pub credit_limit: f64,
    pub credit_currency: String,
    pub status: String,
    /// How far below the agency it was looked up from.
    pub depth: i32,
    pub user_count: i64,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// Whose things somebody can reach: those of everybody in an agency and in the ones below it, or only their own.
#[derive(Clone, Copy, Debug)]
pub struct Reach {
    pub above: i64,
    pub user_id: Option<i64>,
}

#[derive(Clone, Debug)]
pub struct NewAgency {
    pub organization_id: i64,
    pub parent_id: Option<i64>,
    pub name: String,
    pub contact_email: String,
    pub contact_phone: String,
    pub default_language: String,
    pub default_currency: String,
    pub commission_percent: Option<f64>,
    pub country_code: Option<String>,
    pub card_commission_mode: String,
    pub credit_limit: f64,
    pub credit_currency: String,
}

// A macro, so that every lookup shares one list of columns and the statement stays a literal.
macro_rules! select_agency {
    ($condition:literal) => {
        concat!(
            "SELECT a.id, a.organization_id, a.parent_id, a.name, coalesce(a.contact_email, '') AS contact_email,
                 coalesce(a.contact_phone, '') AS contact_phone, a.default_language, a.default_currency,
                 a.commission_percent::float8 AS commission_percent, a.country_code, a.card_commission_mode,
                 a.credit_limit::float8 AS credit_limit, a.credit_currency, a.status, c.depth,
                 (SELECT count(*) FROM own_portal.retail_users u WHERE u.agency_id = a.id) AS user_count,
                 a.created_at, a.updated_at
             FROM own_portal.retail_agencies a
             JOIN own_portal.retail_agency_closure c ON c.descendant_id = a.id
             WHERE ",
            $condition
        )
    };
}

/// The agency `id` when it is `above` or below it. Any other is not there for `above`.
pub async fn find_below(above: i64, id: i64) -> Result<Option<Agency>> {
    db::default_connection()?
        .query(select_agency!("c.ancestor_id = $1 AND c.descendant_id = $2"))
        .bind(above)
        .bind(id)
        .select_one_as()
        .await
}

/// Where an agency is written to: its own address, and its active admins. An address can be there twice.
pub async fn mailbox(id: i64) -> Result<Vec<String>> {
    let addresses = db::query!(
        "SELECT address FROM (
             SELECT 0 AS place, contact_email AS address FROM own_portal.retail_agencies
             WHERE id = {id} AND contact_email IS NOT NULL
             UNION ALL
             SELECT id, email FROM own_portal.retail_users
             WHERE agency_id = {id} AND role = 'admin' AND status = 'active') AS mailbox
         ORDER BY place"
    );
    let addresses = addresses.select_as::<(String,)>().await?;
    Ok(addresses.into_iter().map(|(address,)| address).collect())
}

/// `above` and everything below it, level by level.
pub async fn all_below(above: i64) -> Result<Vec<Agency>> {
    db::default_connection()?
        .query(select_agency!(
            "c.ancestor_id = $1 ORDER BY c.depth, lower(a.name), a.id"
        ))
        .bind(above)
        .select_as()
        .await
}

/// The agencies of an organization that have none above them.
pub async fn roots(organization_id: i64) -> Result<Vec<Agency>> {
    db::default_connection()?
        .query(select_agency!(
            "c.ancestor_id = a.id AND a.organization_id = $1 AND a.parent_id IS NULL ORDER BY lower(a.name), a.id"
        ))
        .bind(organization_id)
        .select_as()
        .await
}

/// Reads an agency nobody else can change until the transaction ends.
pub async fn lock(tx: &mut Transaction<'_>, id: i64) -> Result<Option<Agency>> {
    tx.query(select_agency!(
        "c.ancestor_id = $1 AND c.descendant_id = $1 FOR UPDATE OF a"
    ))
    .bind(id)
    .select_one_as()
    .await
}

/// One agency between us and the one that sells.
#[derive(Clone, Debug, PartialEq, db::FromRow)]
pub struct Level {
    pub agency_id: i64,
    pub name: String,
    /// What the level above earns on this one. `None` when nobody set it.
    pub commission_percent: Option<f64>,
}

/// The agencies from the root down to `id`, which comes last. Empty when there is no such agency.
pub async fn chain(id: i64) -> Result<Vec<Level>> {
    db::query!(
        "SELECT a.id AS agency_id, a.name, a.commission_percent::float8 AS commission_percent
         FROM own_portal.retail_agency_closure c
         JOIN own_portal.retail_agencies a ON a.id = c.ancestor_id
         WHERE c.descendant_id = {id}
         ORDER BY c.depth DESC"
    )
    .select_as()
    .await
}

/// Where an agency sells: its own country, or that of the nearest agency above it that has one.
pub async fn country_of(id: i64) -> Result<Option<String>> {
    db::query!(
        "SELECT a.country_code FROM own_portal.retail_agency_closure c
         JOIN own_portal.retail_agencies a ON a.id = c.ancestor_id
         WHERE c.descendant_id = {id} AND a.country_code <> ''
         ORDER BY c.depth LIMIT 1"
    )
    .scalar()
    .await
}

/// Adds an agency under its parent and returns the id. A name that another agency under the same parent has is a
/// unique violation.
pub async fn create(tx: &mut Transaction<'_>, agency: &NewAgency, actor: &str) -> Result<i64> {
    let NewAgency {
        organization_id,
        parent_id,
        name,
        contact_email,
        contact_phone,
        default_language,
        default_currency,
        commission_percent,
        country_code,
        card_commission_mode,
        credit_limit,
        credit_currency,
    } = agency;
    let (commission_percent, credit_limit) = (commission_percent.map(Money), Money(*credit_limit));
    let id = db::query!(
        tx,
        "INSERT INTO own_portal.retail_agencies
             (organization_id, parent_id, name, contact_email, contact_phone, default_language, default_currency,
              commission_percent, credit_limit, credit_currency, card_commission_mode, country_code, created_by,
              updated_by)
         VALUES ({organization_id}, {parent_id}, {name}, nullif(btrim({contact_email}), ''),
             nullif(btrim({contact_phone}), ''), {default_language}, {default_currency}, {commission_percent},
             {credit_limit}, {credit_currency}, {card_commission_mode}, {country_code}, {actor}, {actor})
         RETURNING id"
    )
    .insert_returning_id()
    .await?;
    let id = id.ok_or_else(|| laravel::Error::msg("a new agency has no id"))?;
    db::query!(
        tx,
        "INSERT INTO own_portal.retail_agency_closure (ancestor_id, descendant_id, depth)
         SELECT {id}::bigint, {id}::bigint, 0
         UNION ALL
         SELECT ancestor_id, {id}::bigint, depth + 1 FROM own_portal.retail_agency_closure
         WHERE descendant_id = {parent_id}::bigint"
    )
    .insert()
    .await?;
    Ok(id)
}

/// Writes what can change of a [locked](lock) agency.
pub async fn update(tx: &mut Transaction<'_>, agency: &Agency, actor: &str) -> Result<()> {
    let Agency {
        id,
        name,
        contact_email,
        contact_phone,
        default_language,
        default_currency,
        commission_percent,
        country_code,
        card_commission_mode,
        credit_limit,
        credit_currency,
        status,
        ..
    } = agency;
    let (commission_percent, credit_limit) = (commission_percent.map(Money), Money(*credit_limit));
    db::query!(
        tx,
        "UPDATE own_portal.retail_agencies
         SET name = {name}, contact_email = nullif(btrim({contact_email}), ''),
             contact_phone = nullif(btrim({contact_phone}), ''), default_language = {default_language},
             default_currency = {default_currency}, commission_percent = {commission_percent},
             country_code = {country_code}, card_commission_mode = {card_commission_mode},
             credit_limit = {credit_limit}, credit_currency = {credit_currency}, status = {status},
             updated_by = {actor}, updated_at = now()
         WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(())
}

/// Suspends a [locked](lock) agency or lets it sell again, and touches nothing else of it.
pub async fn set_status(tx: &mut Transaction<'_>, id: i64, status: &str, actor: &str) -> Result<()> {
    db::query!(
        tx,
        "UPDATE own_portal.retail_agencies SET status = {status}, updated_by = {actor}, updated_at = now()
         WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(())
}

/// Whether an API client has this agency as its own.
pub async fn is_linked(tx: &mut Transaction<'_>, id: i64) -> Result<bool> {
    let is_linked = db::query!(
        tx,
        "SELECT EXISTS (SELECT 1 FROM own_portal.client_retail_links WHERE agency_id = {id})"
    );
    Ok(is_linked.scalar::<bool>().await? == Some(true))
}

/// Forgets that an agency was suspended because its API client was. Somebody has decided about the agency itself,
/// so the client's return must not bring it back.
pub async fn forget_client_suspension(tx: &mut Transaction<'_>, id: i64) -> Result<()> {
    db::query!(
        tx,
        "UPDATE own_portal.client_retail_links SET agency_suspended_by_client = FALSE, updated_at = now()
         WHERE agency_id = {id} AND agency_suspended_by_client"
    )
    .update()
    .await?;
    Ok(())
}

/// The client of the partner API that an operator linked to a root agency.
#[derive(Clone, Debug, db::FromRow)]
pub struct LinkedClient {
    pub id: i64,
    pub is_active: bool,
    /// The API key its bookings belong to. Empty while it has none.
    pub key: String,
}

/// A link into another organization counts as none: it would show an agency the bookings of a stranger.
pub async fn linked_client(agency_id: i64) -> Result<Option<LinkedClient>> {
    db::query!(
        "SELECT c.id, c.status = 'active' AS is_active, btrim(coalesce(c.api_key, '')) AS key
         FROM own_portal.client_retail_links l
         JOIN own_portal.clients c ON c.id = l.client_id
         JOIN own_portal.retail_agencies a ON a.id = l.agency_id
         WHERE l.agency_id = {agency_id} AND c.organization_id = a.organization_id"
    )
    .select_one_as()
    .await
}
