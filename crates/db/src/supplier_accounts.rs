//! `own_portal.supplier_accounts`: further logins at one supplier, each for the bookings of one client, one agency, or
//! nobody yet.
//!
//! An account belongs to a profile of its supplier and has nothing but credentials of its own. It is switched off and
//! never deleted, so that a booked line can always say which login it was booked with.
//!
//! Who an account is for stands in the account itself. That is chosen where the access of a client or an agency is
//! changed, and not where the account is.

use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, Transaction};
use serde::Serialize;

use crate::supplier_access::{Holder, Kind};
use crate::supplier_profiles::Sealed;

/// The adapters whose suppliers can give us more than one login.
pub const ADAPTERS_WITH_ACCOUNTS: &[&str] = &["juniper"];

#[derive(Clone, Debug, db::FromRow)]
pub struct Account {
    pub id: i64,
    pub supplier_id: i64,
    pub supplier_code: String,
    pub supplier_name: String,
    pub adapter_id: i64,
    pub adapter_code: String,
    pub code: String,
    pub name: String,
    pub enabled: bool,
    pub client_id: Option<i64>,
    pub client_name: Option<String>,
    pub agency_id: Option<i64>,
    pub agency_name: Option<String>,
    /// The sealed credentials. Only the names of their fields may ever be shown.
    pub ciphertext: Vec<u8>,
    pub nonce: Vec<u8>,
    pub secret_key_version: i32,
    pub updated_by: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Clone, Debug)]
pub struct NewAccount {
    pub supplier_id: i64,
    pub adapter_id: i64,
    pub code: String,
    pub name: String,
    pub enabled: bool,
    pub credentials: Sealed,
}

/// `None` leaves alone what is stored.
#[derive(Clone, Debug)]
pub struct AccountChange {
    pub name: String,
    pub enabled: Option<bool>,
    pub credentials: Option<Sealed>,
}

// A macro, so that every lookup shares one list of columns and the statement stays a literal.
macro_rules! select_accounts {
    ($condition:literal) => {
        concat!(
            "SELECT sa.id, sa.supplier_id, coalesce(s.code, '') AS supplier_code, s.name AS supplier_name,
                 sa.adapter_id, a.code AS adapter_code, sa.code, sa.name, sa.enabled, sa.client_id,
                 c.name AS client_name, sa.retail_agency_id AS agency_id, ra.name AS agency_name,
                 sa.secret_ciphertext AS ciphertext, sa.secret_nonce AS nonce, sa.secret_key_version, sa.updated_by,
                 sa.created_at, sa.updated_at
             FROM own_portal.supplier_accounts sa
             JOIN own_portal.suppliers s ON s.id = sa.supplier_id
             JOIN own_portal.adapters a ON a.id = sa.adapter_id
             LEFT JOIN own_portal.clients c ON c.id = sa.client_id
             LEFT JOIN own_portal.retail_agencies ra ON ra.id = sa.retail_agency_id
             WHERE ",
            $condition
        )
    };
}

/// The accounts of an organization by supplier, or of one of its suppliers.
pub async fn of_organization(organization_id: i64, supplier_id: Option<i64>) -> Result<Vec<Account>> {
    let accounts = db::default_connection()?.query(select_accounts!(
        "s.organization_id = $1 AND ($2::bigint IS NULL OR s.id = $2)
         ORDER BY lower(s.name), s.code, sa.code"
    ));
    accounts.bind(organization_id).bind(supplier_id).select_as().await
}

pub async fn find(id: i64) -> Result<Option<Account>> {
    let account = db::default_connection()?.query(select_accounts!("sa.id = $1"));
    account.bind(id).select_one_as().await
}

/// Fails with a [unique violation](db::is_unique_violation) when the supplier has an account with this code.
pub async fn create(account: &NewAccount, actor: &str) -> Result<i64> {
    let Sealed {
        ciphertext,
        nonce,
        key_version,
    } = &account.credentials;
    let created = db::query!(
        "INSERT INTO own_portal.supplier_accounts (supplier_id, adapter_id, code, name, enabled, secret_ciphertext,
             secret_nonce, secret_key_version, created_by, updated_by)
         VALUES ({account.supplier_id}, {account.adapter_id}, {account.code}, {account.name}, {account.enabled},
             {ciphertext}, {nonce}, {key_version}, {actor}, {actor})
         RETURNING id"
    );
    let id: Option<i64> = created.scalar().await?;
    id.ok_or_else(|| laravel::Error::msg("the new supplier account has no id"))
}

/// Says whether the supplier has such an account.
pub async fn update(supplier_id: i64, id: i64, change: &AccountChange, actor: &str) -> Result<bool> {
    let sealed = change.credentials.as_ref();
    let ciphertext = sealed.map(|sealed| &*sealed.ciphertext);
    let nonce = sealed.map(|sealed| &*sealed.nonce);
    let key_version = sealed.map(|sealed| sealed.key_version);
    let updated = db::query!(
        "UPDATE own_portal.supplier_accounts
            SET name = {change.name}, enabled = coalesce({change.enabled}::boolean, enabled),
                secret_ciphertext = coalesce({ciphertext}::bytea, secret_ciphertext),
                secret_nonce = coalesce({nonce}::bytea, secret_nonce),
                secret_key_version = coalesce({key_version}::int, secret_key_version),
                updated_by = {actor}, updated_at = now()
          WHERE id = {id} AND supplier_id = {supplier_id}"
    );
    Ok(updated.update().await? > 0)
}

/// An account as whoever chooses one reads it.
#[derive(Clone, Debug, db::FromRow)]
pub struct Bound {
    pub id: i64,
    pub code: String,
    pub client_id: Option<i64>,
    pub agency_id: Option<i64>,
}

impl Bound {
    /// Whether it is this client's or this agency's.
    #[must_use]
    pub fn belongs_to(&self, holder: Holder) -> bool {
        let owner = match holder.kind {
            Kind::Client => self.client_id,
            Kind::Agency => self.agency_id,
        };
        owner == Some(holder.id)
    }

    #[must_use]
    pub fn is_free(&self) -> bool {
        self.client_id.is_none() && self.agency_id.is_none()
    }
}

/// Reads an account of a supplier and keeps it from being given to somebody else until the end of the transaction.
pub async fn lock(tx: &mut Transaction<'_>, supplier_id: i64, id: i64) -> Result<Option<Bound>> {
    db::query!(
        tx,
        "SELECT id, code, client_id, retail_agency_id AS agency_id FROM own_portal.supplier_accounts
         WHERE id = {id} AND supplier_id = {supplier_id} FOR UPDATE"
    )
    .select_one_as()
    .await
}

/// Gives an account to a client or an agency and takes the one it had at this supplier away. `None` only takes away.
///
/// The old one goes first: nobody has two accounts at one supplier, not even for a moment.
pub async fn assign(
    tx: &mut Transaction<'_>,
    holder: Holder,
    supplier_id: i64,
    account_id: Option<i64>,
    actor: &str,
) -> Result<()> {
    let (client_id, agency_id) = holder.ids();
    db::query!(
        tx,
        "UPDATE own_portal.supplier_accounts
            SET client_id = CASE WHEN {client_id}::bigint IS NULL THEN client_id END,
                retail_agency_id = CASE WHEN {agency_id}::bigint IS NULL THEN retail_agency_id END,
                updated_by = {actor}, updated_at = now()
          WHERE supplier_id = {supplier_id} AND id IS DISTINCT FROM {account_id}::bigint
            AND (client_id = {client_id} OR retail_agency_id = {agency_id})"
    )
    .update()
    .await?;
    db::query!(
        tx,
        "UPDATE own_portal.supplier_accounts
            SET client_id = coalesce({client_id}, client_id), retail_agency_id = coalesce({agency_id}, retail_agency_id),
                updated_by = {actor}, updated_at = now()
          WHERE id = {account_id}
            AND (client_id IS DISTINCT FROM coalesce({client_id}, client_id)
                 OR retail_agency_id IS DISTINCT FROM coalesce({agency_id}, retail_agency_id))"
    )
    .update()
    .await?;
    Ok(())
}

/// The suppliers with accounts that a client or an agency may be served by and has no account at: neither one of its
/// own nor, for an agency, one of an agency above it.
pub async fn missing(tx: &mut Transaction<'_>, organization_id: i64, holder: Holder) -> Result<Vec<String>> {
    let suppliers: Vec<(String,)> = match holder.kind {
        Kind::Client => {
            db::query!(
                tx,
                "SELECT s.code FROM own_portal.suppliers s
                 WHERE s.organization_id = {organization_id}
                   AND EXISTS (SELECT 1 FROM own_portal.supplier_accounts x WHERE x.supplier_id = s.id)
                   AND NOT EXISTS (SELECT 1 FROM own_portal.supplier_access_rules r
                                   WHERE r.client_id = {holder.id} AND lower(s.code) <> ALL(r.supplier_codes))
                   AND NOT EXISTS (SELECT 1 FROM own_portal.supplier_accounts b
                                   WHERE b.supplier_id = s.id AND b.client_id = {holder.id})
                 ORDER BY s.code"
            )
            .select_as()
            .await?
        }
        Kind::Agency => {
            db::query!(
                tx,
                "SELECT s.code FROM own_portal.suppliers s
                 WHERE s.organization_id = {organization_id}
                   AND EXISTS (SELECT 1 FROM own_portal.supplier_accounts x WHERE x.supplier_id = s.id)
                   AND NOT EXISTS (SELECT 1 FROM own_portal.retail_agency_closure k
                                   JOIN own_portal.supplier_access_rules r ON r.retail_agency_id = k.ancestor_id
                                   WHERE k.descendant_id = {holder.id} AND lower(s.code) <> ALL(r.supplier_codes))
                   AND NOT EXISTS (SELECT 1 FROM own_portal.retail_agency_closure k
                                   JOIN own_portal.supplier_accounts b ON b.retail_agency_id = k.ancestor_id
                                   WHERE k.descendant_id = {holder.id} AND b.supplier_id = s.id)
                 ORDER BY s.code"
            )
            .select_as()
            .await?
        }
    };
    Ok(suppliers.into_iter().map(|(code,)| code).collect())
}

/// Somebody who may be served by a supplier with accounts and has none: the supplier is closed for them.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Unbound {
    #[serde(skip)]
    pub supplier_id: i64,
    /// `client` or `retail_agency`.
    pub kind: String,
    pub id: i64,
    pub name: String,
    pub status: String,
}

/// Everybody without an account at the suppliers of an organization that have some, or at one of them.
pub async fn unbound(organization_id: i64, supplier_id: Option<i64>) -> Result<Vec<Unbound>> {
    db::query!(
        "WITH with_accounts AS (
           SELECT s.id, lower(s.code) AS code FROM own_portal.suppliers s
           WHERE s.organization_id = {organization_id} AND ({supplier_id}::bigint IS NULL OR s.id = {supplier_id})
             AND EXISTS (SELECT 1 FROM own_portal.supplier_accounts x WHERE x.supplier_id = s.id)
         )
         SELECT s.id AS supplier_id, 'client' AS kind, c.id, c.name, c.status
         FROM with_accounts s, own_portal.clients c
         WHERE c.organization_id = {organization_id}
           AND NOT EXISTS (SELECT 1 FROM own_portal.supplier_accounts b
                           WHERE b.supplier_id = s.id AND b.client_id = c.id)
           AND NOT EXISTS (SELECT 1 FROM own_portal.supplier_access_rules r
                           WHERE r.client_id = c.id AND s.code <> ALL(r.supplier_codes))
         UNION ALL
         SELECT s.id, 'retail_agency', a.id, a.name, a.status
         FROM with_accounts s, own_portal.retail_agencies a
         WHERE a.organization_id = {organization_id}
           AND NOT EXISTS (SELECT 1 FROM own_portal.retail_agency_closure k
                           JOIN own_portal.supplier_access_rules r ON r.retail_agency_id = k.ancestor_id
                           WHERE k.descendant_id = a.id AND s.code <> ALL(r.supplier_codes))
           AND NOT EXISTS (SELECT 1 FROM own_portal.retail_agency_closure k
                           JOIN own_portal.supplier_accounts b ON b.retail_agency_id = k.ancestor_id
                           WHERE k.descendant_id = a.id AND b.supplier_id = s.id)
         ORDER BY 2, 4, 3"
    )
    .select_as()
    .await
}
