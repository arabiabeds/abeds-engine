//! `own_portal.api_credentials`: every key the partner API accepts.
//!
//! ```text
//! without a portal account   a partner's key, looked after by our operators: see partner_keys
//! with one                   a developer's own key for the test mode, which stops working with its account
//! ```
//!
//! Here is what the sign-in reads, and the keys of the developers. The Go service writes the table too, so this side reads
//! it again and again to notice a change.

use jiff::Timestamp;
use laravel::Result;
use laravel::db;

/// A key that works. Its secrets are sealed with `SUPPLIER_CREDENTIALS_KEY`, each nonce in a column of its own.
#[derive(Clone, Debug, db::FromRow)]
pub struct ApiCredential {
    pub organization_id: i64,
    pub name: String,
    pub api_key: String,
    pub mode: String,
    /// What the key may call. `None` is everything.
    #[db(json)]
    pub modules: Option<Vec<String>>,
    /// The account of the portal it belongs to. `None` for a partner's key.
    pub portal_user_id: Option<i64>,
    pub secret_ciphertext: Vec<u8>,
    pub secret_nonce: Vec<u8>,
    /// The secret before the last change, which works until `previous_secret_until`. All three are there or none.
    pub previous_secret_ciphertext: Option<Vec<u8>>,
    pub previous_secret_nonce: Option<Vec<u8>>,
    pub previous_secret_until: Option<Timestamp>,
}

/// The usable credentials. A key stops working with its owner's account; a key without an owner
/// depends on its own status only, which is why the join must stay a left join.
pub async fn active() -> Result<Vec<ApiCredential>> {
    db::query!(
        "SELECT c.organization_id, c.name, c.api_key, c.mode, to_jsonb(c.modules) AS modules,
             c.portal_user_id, c.secret_ciphertext, c.secret_nonce,
             c.previous_secret_ciphertext, c.previous_secret_nonce, c.previous_secret_until
         FROM own_portal.api_credentials c
         LEFT JOIN own_portal.portal_users u ON u.id = c.portal_user_id
         WHERE c.status = 'active' AND (c.portal_user_id IS NULL OR u.status = 'active')
         ORDER BY c.id"
    )
    .select_as()
    .await
}

/// A key as its account sees it.
#[derive(Clone, Debug, db::FromRow)]
pub struct OwnCredential {
    pub name: String,
    pub api_key: String,
    pub mode: String,
    pub secret_ciphertext: Vec<u8>,
    pub secret_nonce: Vec<u8>,
    pub created_at: Timestamp,
}

/// The active keys of a portal account, the newest first.
pub async fn of_account(portal_user_id: i64) -> Result<Vec<OwnCredential>> {
    db::query!(
        "SELECT name, api_key, mode, secret_ciphertext, secret_nonce, created_at
         FROM own_portal.api_credentials
         WHERE portal_user_id = {portal_user_id} AND status = 'active'
         ORDER BY created_at DESC, id DESC"
    )
    .select_as()
    .await
}

pub struct NewCredential<'a> {
    pub organization_id: i64,
    pub portal_user_id: i64,
    pub name: &'a str,
    pub api_key: String,
    pub mode: &'static str,
    pub secret_ciphertext: Vec<u8>,
    pub secret_nonce: Vec<u8>,
}

/// Stores a key, unless its owner has an active one of that mode. Two first visits at once so give one key. The answer
/// says whether this is the one.
pub async fn create_missing(new: NewCredential<'_>, by: &str) -> Result<bool> {
    let NewCredential {
        organization_id,
        portal_user_id,
        name,
        api_key,
        mode,
        secret_ciphertext,
        secret_nonce,
    } = new;
    let created = db::query!(
        "INSERT INTO own_portal.api_credentials
             (organization_id, portal_user_id, name, api_key, mode, secret_ciphertext, secret_nonce, created_by)
         VALUES ({organization_id}, {portal_user_id}, {name}, {api_key}, {mode}, {secret_ciphertext}, {secret_nonce}, {by})
         ON CONFLICT (portal_user_id, mode) WHERE status = 'active' DO NOTHING"
    )
    .insert()
    .await?;
    Ok(created.rows_affected() > 0)
}
