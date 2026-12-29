//! The keys of partners in `own_portal.api_credentials`, as our operators look after them, and what was done to each in
//! `own_portal.api_credential_events`.
//!
//! A key is the name of everything its partner owns (bookings, holds, webhooks, the credit account), so it never changes and
//! no row is deleted. A live key belongs to the client whose `clients.api_key` names it, a test key to the one in
//! `client_id`. The table says `revoked` for a key that is disabled; it can be enabled again.
//!
//! Every write goes with its event in one transaction. No event has a secret in it, in any form. Who writes for a client
//! locks the client first ([`client_links::lock`](crate::client_links::lock)) and then the key ([`lock`]).

use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, Transaction};
use serde::Serialize;
use serde_json::Value;

use crate::api_credentials::ApiCredential;
use crate::text_array::TextArray;

/// A key as an operator reads it. What is sealed in it is for this server only, and no answer has it.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct PartnerKey {
    pub api_key: String,
    pub name: String,
    pub mode: String,
    /// `active` or `disabled`.
    pub status: String,
    /// Empty for a key that may call everything.
    #[db(json)]
    pub modules: Vec<String>,
    pub client_id: Option<i64>,
    pub client_name: String,
    pub created_by: String,
    pub created_at: Timestamp,
    pub updated_by: String,
    pub updated_at: Option<Timestamp>,
    pub secret_rotated_at: Option<Timestamp>,
    /// How long the secret before this one still works, when it does.
    pub previous_secret_until: Option<Timestamp>,
    #[serde(skip)]
    organization_id: i64,
    #[serde(skip)]
    secret_ciphertext: Vec<u8>,
    #[serde(skip)]
    secret_nonce: Vec<u8>,
    #[serde(skip)]
    previous_secret_ciphertext: Option<Vec<u8>>,
    #[serde(skip)]
    previous_secret_nonce: Option<Vec<u8>>,
    /// As it is stored, also when that time is over.
    #[serde(skip)]
    previous_secret_end: Option<Timestamp>,
}

impl PartnerKey {
    /// The key as [`active`](crate::api_credentials::active) reads the same row. `None` for a disabled one, which it does
    /// not read.
    #[must_use]
    pub fn credential(&self) -> Option<ApiCredential> {
        (self.status == "active").then(|| ApiCredential {
            organization_id: self.organization_id,
            name: self.name.clone(),
            api_key: self.api_key.clone(),
            mode: self.mode.clone(),
            modules: Some(self.modules.clone()).filter(|modules| !modules.is_empty()),
            portal_user_id: None,
            secret_ciphertext: self.secret_ciphertext.clone(),
            secret_nonce: self.secret_nonce.clone(),
            previous_secret_ciphertext: self.previous_secret_ciphertext.clone(),
            previous_secret_nonce: self.previous_secret_nonce.clone(),
            previous_secret_until: self.previous_secret_end,
        })
    }
}

/// What was done to a key, and by whom.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Event {
    pub action: String,
    pub actor: String,
    #[db(json)]
    pub details: Value,
    pub created_at: Timestamp,
}

/// A secret as it is stored.
#[derive(Clone, Debug, db::FromRow)]
pub struct Sealed {
    pub secret_nonce: Vec<u8>,
    pub secret_ciphertext: Vec<u8>,
}

/// What a write decides on, read under the lock of the row.
#[derive(Clone, Debug, db::FromRow)]
pub struct Locked {
    pub id: i64,
    pub mode: String,
    pub is_active: bool,
    /// Whether the secret before the last change still works.
    pub is_rotating: bool,
}

pub struct NewPartnerKey<'a> {
    pub organization_id: i64,
    pub name: &'a str,
    pub api_key: &'a str,
    pub mode: &'static str,
    pub modules: Option<&'a [String]>,
    /// The client of a test key.
    pub client_id: Option<i64>,
    pub secret: Sealed,
}

/// A row that an import compares with what it was given.
#[derive(Clone, Debug, db::FromRow)]
pub struct Stored {
    pub organization_id: i64,
    pub name: String,
    pub api_key: String,
    pub mode: String,
    #[db(json)]
    pub modules: Vec<String>,
    pub is_developer: bool,
    pub is_active: bool,
    /// Whether an operator has changed it since it was stored.
    pub is_edited: bool,
    pub secret_nonce: Vec<u8>,
    pub secret_ciphertext: Vec<u8>,
}

// A macro, so that the list and the single key share one list of columns and the statement stays a literal.
macro_rules! select_keys {
    ($condition:literal) => {
        concat!(
            "SELECT c.api_key, c.name, c.mode, CASE c.status WHEN 'active' THEN 'active' ELSE 'disabled' END AS status,
                 coalesce(to_jsonb(c.modules), '[]') AS modules, k.id AS client_id, coalesce(k.name, '') AS client_name,
                 coalesce(c.created_by, '') AS created_by, c.created_at, coalesce(c.updated_by, '') AS updated_by,
                 c.updated_at, c.secret_rotated_at,
                 CASE WHEN c.previous_secret_until > now() THEN c.previous_secret_until END AS previous_secret_until,
                 c.organization_id, c.secret_ciphertext, c.secret_nonce, c.previous_secret_ciphertext,
                 c.previous_secret_nonce, c.previous_secret_until AS previous_secret_end
             FROM own_portal.api_credentials c
             LEFT JOIN LATERAL (
                 SELECT k.id, k.name FROM own_portal.clients k
                 WHERE k.organization_id = c.organization_id AND (k.id = c.client_id OR k.api_key = c.api_key)
                 ORDER BY (k.id = c.client_id) DESC NULLS LAST LIMIT 1
             ) k ON true
             WHERE ",
            $condition
        )
    };
}

/// The keys of an organization by name, the disabled ones too.
pub async fn of_organization(organization_id: i64) -> Result<Vec<PartnerKey>> {
    db::default_connection()?
        .query(select_keys!(
            "c.organization_id = $1 AND c.portal_user_id IS NULL ORDER BY lower(c.name), c.id"
        ))
        .bind(organization_id)
        .select_as()
        .await
}

pub async fn find(tx: &mut Transaction<'_>, id: i64) -> Result<Option<PartnerKey>> {
    tx.query(select_keys!("c.id = $1")).bind(id).select_one_as().await
}

/// What was done to a key, the newest first and at most `most` of it. `None` when the organization has no such key.
pub async fn events(organization_id: i64, api_key: &str, most: i64) -> Result<Option<Vec<Event>>> {
    let id: Option<i64> = db::query!(
        "SELECT id FROM own_portal.api_credentials
         WHERE api_key = {api_key} AND organization_id = {organization_id} AND portal_user_id IS NULL"
    )
    .scalar()
    .await?;
    let Some(id) = id else { return Ok(None) };
    let events = db::query!(
        "SELECT action, actor, details, created_at FROM own_portal.api_credential_events
         WHERE credential_id = {id} ORDER BY id DESC LIMIT {most}"
    );
    events.select_as().await.map(Some)
}

/// Those of `api_keys` that the table does not have in any state, sorted.
pub async fn missing(api_keys: &[String]) -> Result<Vec<String>> {
    let api_keys = TextArray(api_keys);
    let missing: Vec<(String,)> = db::query!(
        "SELECT k FROM unnest({api_keys}::text[]) k
         WHERE NOT EXISTS (SELECT 1 FROM own_portal.api_credentials c WHERE c.api_key = k)
         ORDER BY k"
    )
    .select_as()
    .await?;
    Ok(missing.into_iter().map(|(key,)| key).collect())
}

/// The newest secrets that are stored. The key of this server has to open one of them, or it is not the one they were
/// sealed with.
pub async fn newest_secrets(tx: &mut Transaction<'_>) -> Result<Vec<Sealed>> {
    db::query!(
        tx,
        "(SELECT secret_nonce, secret_ciphertext FROM own_portal.api_credentials ORDER BY id DESC LIMIT 3)
         UNION ALL
         (SELECT secret_nonce, secret_ciphertext FROM own_portal.supplier_adapter_profiles
          WHERE secret_ciphertext IS NOT NULL AND secret_nonce IS NOT NULL ORDER BY id DESC LIMIT 3)"
    )
    .select_as()
    .await
}

/// Locks a key of a partner. `None` when the organization has no such key.
pub async fn lock(tx: &mut Transaction<'_>, organization_id: i64, api_key: &str) -> Result<Option<Locked>> {
    db::query!(
        tx,
        "SELECT id, mode, status = 'active' AS is_active,
             coalesce(previous_secret_until > now(), false) AS is_rotating
         FROM own_portal.api_credentials
         WHERE api_key = {api_key} AND organization_id = {organization_id} AND portal_user_id IS NULL
         FOR UPDATE"
    )
    .select_one_as()
    .await
}

/// Stores a key and answers with its id, or `None` when there is one with that name already. A client that has a test key
/// is a unique violation.
pub async fn create(tx: &mut Transaction<'_>, new: NewPartnerKey<'_>, actor: &str) -> Result<Option<i64>> {
    let NewPartnerKey {
        organization_id,
        name,
        api_key,
        mode,
        modules,
        client_id,
        secret: Sealed {
            secret_nonce,
            secret_ciphertext,
        },
    } = new;
    let modules = modules.map(TextArray);
    db::query!(
        tx,
        "INSERT INTO own_portal.api_credentials
             (organization_id, name, api_key, mode, modules, client_id, secret_ciphertext, secret_nonce, created_by)
         VALUES ({organization_id}, {name}, {api_key}, {mode}, {modules}::text[], {client_id}, {secret_ciphertext},
             {secret_nonce}, {actor})
         ON CONFLICT (api_key) DO NOTHING
         RETURNING id"
    )
    .scalar()
    .await
}

/// Makes a live key the one of a client. `false` when the client has one.
pub async fn give_to_client(tx: &mut Transaction<'_>, client_id: i64, api_key: &str, actor: &str) -> Result<bool> {
    let given = db::query!(
        tx,
        "UPDATE own_portal.clients SET api_key = {api_key}, updated_by = {actor}, updated_at = now()
         WHERE id = {client_id} AND coalesce(api_key, '') = ''"
    );
    Ok(given.update().await? > 0)
}

/// Replaces the secret of a [locked](lock) key. The old one works for `grace` more seconds, or no longer when there are
/// none. Answers with the moment it ends.
pub async fn replace_secret(
    tx: &mut Transaction<'_>,
    id: i64,
    secret: Sealed,
    grace: i64,
    actor: &str,
) -> Result<Option<Timestamp>> {
    let Sealed {
        secret_nonce,
        secret_ciphertext,
    } = secret;
    let until: Option<Option<Timestamp>> = db::query!(
        tx,
        "UPDATE own_portal.api_credentials
         SET previous_secret_ciphertext = CASE WHEN {grace}::bigint > 0 THEN secret_ciphertext END,
             previous_secret_nonce = CASE WHEN {grace}::bigint > 0 THEN secret_nonce END,
             previous_secret_until = CASE WHEN {grace}::bigint > 0 THEN now() + make_interval(secs => {grace}::bigint) END,
             secret_ciphertext = {secret_ciphertext}, secret_nonce = {secret_nonce},
             secret_rotated_at = now(), updated_at = now(), updated_by = {actor}
         WHERE id = {id}
         RETURNING previous_secret_until"
    )
    .scalar()
    .await?;
    Ok(until.flatten())
}

/// Enables or disables a [locked](lock) key. Either way the secret before the last change ends.
pub async fn set_active(tx: &mut Transaction<'_>, id: i64, is_active: bool, actor: &str) -> Result<()> {
    let status = if is_active { "active" } else { "revoked" };
    db::query!(
        tx,
        "UPDATE own_portal.api_credentials
         SET status = {status}, revoked_at = CASE WHEN {is_active} THEN NULL ELSE now() END,
             previous_secret_ciphertext = NULL, previous_secret_nonce = NULL, previous_secret_until = NULL,
             updated_at = now(), updated_by = {actor}
         WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(())
}

/// Changes what an operator may edit on a [locked](lock) key. A client that has a test key is a unique violation.
pub async fn update(
    tx: &mut Transaction<'_>,
    id: i64,
    name: &str,
    modules: Option<&[String]>,
    client_id: Option<i64>,
    actor: &str,
) -> Result<()> {
    let modules = modules.map(TextArray);
    db::query!(
        tx,
        "UPDATE own_portal.api_credentials
         SET name = {name}, modules = {modules}::text[], client_id = {client_id}, updated_at = now(), updated_by = {actor}
         WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(())
}

/// Notes what was done to a key. `details` never has a secret in it.
pub async fn record(tx: &mut Transaction<'_>, id: i64, action: &str, actor: &str, details: Value) -> Result<()> {
    db::query!(
        tx,
        "INSERT INTO own_portal.api_credential_events (credential_id, organization_id, action, actor, details)
         SELECT id, organization_id, {action}, {actor}, {details}::jsonb
         FROM own_portal.api_credentials WHERE id = {id}"
    )
    .insert()
    .await?;
    Ok(())
}

/// The rows of these keys, in any state.
pub async fn stored(tx: &mut Transaction<'_>, api_keys: &[String]) -> Result<Vec<Stored>> {
    let api_keys = TextArray(api_keys);
    db::query!(
        tx,
        "SELECT organization_id, name, api_key, mode, coalesce(to_jsonb(modules), '[]') AS modules,
             portal_user_id IS NOT NULL AS is_developer, status = 'active' AS is_active,
             updated_at IS NOT NULL AS is_edited, secret_nonce, secret_ciphertext
         FROM own_portal.api_credentials
         WHERE api_key = ANY({api_keys}::text[])"
    )
    .select_as()
    .await
}

/// Those of `api_keys` that no client has. Live bookings of such a key are refused.
pub async fn without_client(tx: &mut Transaction<'_>, api_keys: &[String]) -> Result<Vec<String>> {
    let api_keys = TextArray(api_keys);
    let without: Vec<(String,)> = db::query!(
        tx,
        "SELECT k FROM unnest({api_keys}::text[]) k
         WHERE NOT EXISTS (SELECT 1 FROM own_portal.clients c WHERE c.api_key = k)
         ORDER BY k"
    )
    .select_as()
    .await?;
    Ok(without.into_iter().map(|(key,)| key).collect())
}
