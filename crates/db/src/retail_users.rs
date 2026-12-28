//! `own_portal.retail_users`, each read together with their agency.
//!
//! One read answers everything a request needs to know about its user, because the user is read
//! again for every request.

use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, Transaction};
use serde::Serialize;

use crate::PasswordHash;

/// As JSON it is a line of the retail site's list of users, so what belongs to the agency stays out.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct RetailUser {
    pub id: i64,
    pub email: String,
    pub full_name: String,
    #[serde(skip)]
    pub password_hash: PasswordHash,
    pub role: String,
    /// `None` for the agency's own.
    pub language: Option<String>,
    pub status: String,
    pub last_login_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub agency_id: i64,
    pub agency_name: String,
    /// `None` for an agency directly under the organization.
    #[serde(skip)]
    pub agency_parent_id: Option<i64>,
    #[serde(skip)]
    pub agency_language: String,
    #[serde(skip)]
    pub agency_currency: String,
    #[serde(skip)]
    pub organization_id: i64,
    /// Whether the agency and every agency above it are active: suspending a master agency suspends
    /// everything below it.
    #[serde(skip)]
    pub agency_active: bool,
}

#[derive(Clone, Debug)]
pub struct NewUser {
    pub email: String,
    pub full_name: String,
    pub password_hash: PasswordHash,
    pub role: String,
    pub language: Option<String>,
}

impl RetailUser {
    #[must_use]
    pub fn may_sign_in(&self) -> bool {
        self.status == "active" && self.agency_active
    }
}

// A macro, so that both lookups share one list of columns and the statement stays a literal. The
// closure table holds an agency as its own ancestor too, so one condition covers the whole chain.
macro_rules! select_user {
    ($condition:literal) => {
        concat!(
            "SELECT u.id, u.email, u.full_name, u.password_hash, u.role, u.language, u.status, u.last_login_at,
                 u.created_at, u.updated_at,
                 a.id AS agency_id, a.name AS agency_name, a.parent_id AS agency_parent_id,
                 a.default_language AS agency_language, a.default_currency AS agency_currency, a.organization_id,
                 NOT EXISTS (SELECT 1 FROM own_portal.retail_agency_closure c
                             JOIN own_portal.retail_agencies up ON up.id = c.ancestor_id
                             WHERE c.descendant_id = u.agency_id AND up.status <> 'active') AS agency_active
             FROM own_portal.retail_users u
             JOIN own_portal.retail_agencies a ON a.id = u.agency_id
             WHERE ",
            $condition
        )
    };
}

pub async fn find(id: i64) -> Result<Option<RetailUser>> {
    db::default_connection()?
        .query(select_user!("u.id = $1"))
        .bind(id)
        .select_one_as()
        .await
}

/// Finds a user by e-mail, ignoring case and surrounding spaces: `email_norm` is the unique column.
pub async fn find_by_email(email: &str) -> Result<Option<RetailUser>> {
    db::default_connection()?
        .query(select_user!("u.email_norm = lower(btrim($1))"))
        .bind(email)
        .select_one_as()
        .await
}

pub async fn touch_login(id: i64) -> Result<()> {
    db::query!("UPDATE own_portal.retail_users SET last_login_at = now() WHERE id = {id}")
        .update()
        .await?;
    Ok(())
}

/// The users of one agency, by name.
pub async fn of_agency(agency_id: i64) -> Result<Vec<RetailUser>> {
    db::default_connection()?
        .query(select_user!("u.agency_id = $1 ORDER BY lower(u.full_name), u.id"))
        .bind(agency_id)
        .select_as()
        .await
}

/// Reads a user nobody else can change until the transaction ends.
///
/// Their agency is locked too. Of two changes at once that each take away one of the last two admins, the second
/// sees the first.
pub async fn lock(tx: &mut Transaction<'_>, id: i64) -> Result<Option<RetailUser>> {
    let user: Option<RetailUser> = tx
        .query(select_user!("u.id = $1 FOR UPDATE OF u"))
        .bind(id)
        .select_one_as()
        .await?;
    if let Some(user) = &user {
        let agency_id = user.agency_id;
        db::query!(
            tx,
            "SELECT 1 FROM own_portal.retail_agencies WHERE id = {agency_id} FOR UPDATE"
        )
        .statement()
        .await?;
    }
    Ok(user)
}

/// Adds a user and returns the id. An e-mail that is taken anywhere on the platform is a unique violation.
pub async fn create(tx: &mut Transaction<'_>, agency_id: i64, user: &NewUser, actor: &str) -> Result<i64> {
    let NewUser {
        email,
        full_name,
        password_hash,
        role,
        language,
    } = user;
    let id = db::query!(
        tx,
        "INSERT INTO own_portal.retail_users
             (agency_id, email, full_name, password_hash, role, language, created_by, updated_by)
         VALUES ({agency_id}, {email}, {full_name}, {password_hash}, {role}, {language}, {actor}, {actor})
         RETURNING id"
    )
    .insert_returning_id()
    .await?;
    id.ok_or_else(|| laravel::Error::msg("a new retail user has no id"))
}

/// Writes what can change of a [locked](lock) user.
pub async fn update(tx: &mut Transaction<'_>, user: &RetailUser, actor: &str) -> Result<()> {
    let RetailUser {
        id,
        full_name,
        password_hash,
        role,
        language,
        status,
        ..
    } = user;
    db::query!(
        tx,
        "UPDATE own_portal.retail_users
         SET full_name = {full_name}, password_hash = {password_hash}, role = {role}, language = {language},
             status = {status}, updated_by = {actor}, updated_at = now()
         WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(())
}

pub async fn has_active_admin(tx: &mut Transaction<'_>, agency_id: i64) -> Result<bool> {
    let has_one = db::query!(
        tx,
        "SELECT EXISTS (SELECT 1 FROM own_portal.retail_users
                        WHERE agency_id = {agency_id} AND role = 'admin' AND status = 'active')"
    );
    Ok(has_one.scalar::<bool>().await? == Some(true))
}
