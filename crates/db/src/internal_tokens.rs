//! `own_portal.internal_api_tokens`. The table holds digests, never a token.
//!
//! A leaked copy of the table opens nothing: a token is looked up by the SHA-256 of what the caller
//! sent. The caller of [`find`] checks expiry and revocation, [`mark_used`] checks them once more.

use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, Transaction};
use serde::Serialize;

/// A stored token without its digest. `None` in `expires_at` means it never expires.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct InternalToken {
    pub id: i64,
    pub organization_id: i64,
    pub display_name: String,
    #[db(json)]
    pub scopes: Vec<String>,
    pub created_at: Timestamp,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<Timestamp>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revoked_at: Option<Timestamp>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<Timestamp>,
}

pub struct NewToken<'a> {
    pub organization_id: i64,
    pub display_name: &'a str,
    pub digest: &'a [u8; 32],
    pub scopes: Vec<String>,
    pub expires_at: Option<Timestamp>,
}

/// Finds revoked and expired tokens too; the caller decides.
pub async fn find(digest: &[u8; 32]) -> Result<Option<InternalToken>> {
    let digest = digest.as_slice();
    db::query!(
        "SELECT id, organization_id, display_name, scopes, created_at, expires_at, revoked_at, last_used_at
         FROM own_portal.internal_api_tokens
         WHERE token_hash = {digest}"
    )
    .select_one_as()
    .await
}

pub async fn create(tx: &mut Transaction<'_>, token: NewToken<'_>) -> Result<InternalToken> {
    let NewToken {
        organization_id,
        display_name,
        digest,
        scopes,
        expires_at,
    } = token;
    let digest = digest.as_slice();
    let created: Option<InternalToken> = db::query!(
        tx,
        "INSERT INTO own_portal.internal_api_tokens (organization_id, display_name, token_hash, scopes, expires_at)
         VALUES ({organization_id}, {display_name}, {digest}, {scopes}, {expires_at})
         RETURNING id, organization_id, display_name, scopes, created_at, expires_at, revoked_at, last_used_at"
    )
    .select_one_as()
    .await?;
    Ok(created.expect("INSERT … RETURNING answers with its row"))
}

/// The tokens of an organization, the newest first, with those that work no more.
pub async fn of_organization(organization_id: i64) -> Result<Vec<InternalToken>> {
    db::query!(
        "SELECT id, organization_id, display_name, scopes, created_at, expires_at, revoked_at, last_used_at
         FROM own_portal.internal_api_tokens
         WHERE organization_id = {organization_id}
         ORDER BY created_at DESC, id DESC"
    )
    .select_as()
    .await
}

/// Says whether the organization has such a token. One that is revoked already keeps its moment.
pub async fn revoke(organization_id: i64, id: i64) -> Result<bool> {
    let revoked = db::query!(
        "UPDATE own_portal.internal_api_tokens SET revoked_at = coalesce(revoked_at, now())
         WHERE id = {id} AND organization_id = {organization_id}"
    );
    Ok(revoked.update().await? > 0)
}

/// Records a use. `false` when the token was revoked or expired in the meantime: the condition
/// closes the gap between reading the token and answering the request.
pub async fn mark_used(id: i64, now: Timestamp) -> Result<bool> {
    let updated = db::query!(
        "UPDATE own_portal.internal_api_tokens
         SET last_used_at = {now}
         WHERE id = {id} AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at > {now})"
    )
    .update()
    .await?;
    Ok(updated == 1)
}
