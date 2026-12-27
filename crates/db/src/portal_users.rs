//! `own_portal.portal_users`: who may sign in to the operator portal.
//!
//! `username_norm` is a generated column, `lower(btrim(username))`, and it is the unique one. A
//! lookup must normalise the same way or it misses the row.

use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, Transaction};
use serde::Serialize;

use crate::PasswordHash;

#[derive(Clone, Debug, db::FromRow)]
pub struct PortalUser {
    pub id: i64,
    pub password_hash: PasswordHash,
    pub role: String,
    /// `None` for a platform owner.
    pub organization_id: Option<i64>,
    pub active: bool,
}

/// Finds a user by name, ignoring case and surrounding spaces. Disabled users are found too: the
/// caller decides on `active`.
pub async fn find(username: &str) -> Result<Option<PortalUser>> {
    db::query!(
        "SELECT id, password_hash, role, organization_id, status = 'active' AS active
         FROM own_portal.portal_users
         WHERE username_norm = lower(btrim({username}))"
    )
    .select_one_as()
    .await
}

/// Whether anybody can sign in at all. A portal without an active user counts as switched off.
pub async fn any_active() -> Result<bool> {
    let any = db::query!("SELECT EXISTS (SELECT 1 FROM own_portal.portal_users WHERE status = 'active')")
        .scalar::<bool>()
        .await?;
    Ok(any.unwrap_or(false))
}

/// An account from the environment, for a table without an active one. `role` is a stored role
/// name; the table refuses a platform owner with an organization and anybody else without one.
pub struct SeedUser {
    pub username: String,
    pub password_hash: PasswordHash,
    pub role: &'static str,
    pub organization_id: Option<i64>,
}

/// Answers how many accounts were created. A name that exists is left alone, so an account an
/// administrator disabled or changed never comes back with the password from the environment.
pub async fn seed(tx: &mut Transaction<'_>, users: Vec<SeedUser>) -> Result<u64> {
    let mut created = 0;
    for user in users {
        let SeedUser {
            username,
            password_hash,
            role,
            organization_id,
        } = user;
        created += db::query!(
            tx,
            "INSERT INTO own_portal.portal_users
                 (username, password_hash, role, organization_id, created_by, updated_by)
             VALUES ({username}, {password_hash}, {role}, {organization_id}, 'system_seed', 'system_seed')
             ON CONFLICT DO NOTHING"
        )
        .update()
        .await?;
    }
    Ok(created)
}

/// An account as the portal lists it.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Account {
    pub id: i64,
    pub username: String,
    pub role: String,
    /// `None` for a platform owner.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub organization_id: Option<i64>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub organization_name: String,
    pub status: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub created_by: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub updated_by: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

pub struct NewAccount<'a> {
    pub username: &'a str,
    pub password_hash: PasswordHash,
    pub role: &'static str,
    pub organization_id: Option<i64>,
}

/// What decides about an account's rights.
#[derive(Clone, Debug, db::FromRow)]
pub struct Standing {
    pub role: String,
    pub organization_id: Option<i64>,
    pub status: String,
}

/// The users of an organization by name, and before them the platform owners when they are wanted.
pub async fn list(organization_id: i64, with_platform_owners: bool) -> Result<Vec<Account>> {
    db::query!(
        "SELECT u.id, u.username, u.role, u.organization_id, coalesce(o.name, '') AS organization_name, u.status,
             coalesce(u.created_by, '') AS created_by, coalesce(u.updated_by, '') AS updated_by, u.created_at, u.updated_at
         FROM own_portal.portal_users u
         LEFT JOIN own_portal.organizations o ON o.id = u.organization_id
         WHERE u.organization_id = {organization_id} OR ({with_platform_owners} AND u.organization_id IS NULL)
         ORDER BY u.organization_id IS NULL DESC, u.username"
    )
    .select_as()
    .await
}

pub async fn account(id: i64) -> Result<Option<Account>> {
    db::query!(
        "SELECT u.id, u.username, u.role, u.organization_id, coalesce(o.name, '') AS organization_name, u.status,
             coalesce(u.created_by, '') AS created_by, coalesce(u.updated_by, '') AS updated_by, u.created_at, u.updated_at
         FROM own_portal.portal_users u
         LEFT JOIN own_portal.organizations o ON o.id = u.organization_id
         WHERE u.id = {id}"
    )
    .select_one_as()
    .await
}

/// Adds an account and returns its id. A name that is taken is a [unique violation](db::is_unique_violation), an unknown
/// organization a [foreign key violation](db::is_foreign_key_violation).
pub async fn create(new: NewAccount<'_>, by: &str) -> Result<i64> {
    let NewAccount {
        username,
        password_hash,
        role,
        organization_id,
    } = new;
    let id = db::query!(
        "INSERT INTO own_portal.portal_users (username, password_hash, role, organization_id, created_by, updated_by)
         VALUES ({username}, {password_hash}, {role}, {organization_id}, {by}, {by})
         RETURNING id"
    );
    Ok(id.scalar().await?.expect("INSERT … RETURNING answers with its row"))
}

/// Locks every account that can sign in and returns their ids. Whoever disables or deletes one takes this lock first:
/// otherwise two of them could each count on the account that the other one takes away.
pub async fn lock_active(tx: &mut Transaction<'_>) -> Result<Vec<i64>> {
    let ids: Vec<(i64,)> = db::query!(
        tx,
        "SELECT id FROM own_portal.portal_users WHERE status = 'active' ORDER BY id FOR UPDATE"
    )
    .select_as()
    .await?;
    Ok(ids.into_iter().map(|(id,)| id).collect())
}

pub async fn lock(tx: &mut Transaction<'_>, id: i64) -> Result<Option<Standing>> {
    db::query!(
        tx,
        "SELECT role, organization_id, status FROM own_portal.portal_users WHERE id = {id} FOR UPDATE"
    )
    .select_one_as()
    .await
}

pub async fn update(tx: &mut Transaction<'_>, id: i64, standing: &Standing, by: &str) -> Result<()> {
    let Standing {
        role,
        organization_id,
        status,
    } = standing;
    db::query!(
        tx,
        "UPDATE own_portal.portal_users
         SET role = {role}, organization_id = {organization_id}, status = {status}, updated_by = {by}, updated_at = now()
         WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(())
}

pub async fn set_password(tx: &mut Transaction<'_>, id: i64, hash: PasswordHash, by: &str) -> Result<()> {
    db::query!(
        tx,
        "UPDATE own_portal.portal_users SET password_hash = {hash}, updated_by = {by}, updated_at = now() WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(())
}

pub async fn delete(tx: &mut Transaction<'_>, id: i64) -> Result<()> {
    let deleted = db::query!(tx, "DELETE FROM own_portal.portal_users WHERE id = {id}");
    deleted.delete().await?;
    Ok(())
}
