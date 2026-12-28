//! `own_portal.adapters`, `supplier_adapter_profiles` and `supplier_credential_read_audit`: the protocols we know, how a
//! supplier is reached over one of them, and who looked at its credentials.
//!
//! The credentials are sealed before they come here. A profile that is listed says only whether it has some, and
//! [`sealed`] is the one way to get at them.

use jiff::Timestamp;
use laravel::Result;
use laravel::db;
use serde::Serialize;
use serde_json::value::RawValue;

use crate::supplier_accounts::ADAPTERS_WITH_ACCOUNTS;
use crate::text_array::TextArray;

/// A protocol that a supplier can be reached over.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Adapter {
    pub id: i64,
    pub code: String,
    pub name: String,
    pub state: String,
    pub driver_key: String,
    pub schema_version: i32,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// How a supplier is reached. The credentials are not part of it.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Profile {
    pub id: i64,
    pub supplier_id: i64,
    pub adapter_id: i64,
    pub adapter_code: String,
    pub enabled: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub endpoint: String,
    #[db(json)]
    pub configuration: Box<RawValue>,
    /// It has credentials.
    #[db(rename = "configured")]
    #[serde(rename = "configured")]
    pub is_configured: bool,
    #[serde(skip_serializing_if = "is_zero")]
    pub secret_key_version: i32,
    /// The supplier can have more than one login over this protocol.
    pub takes_accounts: bool,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

// `skip_serializing_if` hands over a reference.
#[expect(clippy::trivially_copy_pass_by_ref)]
fn is_zero(version: &i32) -> bool {
    *version == 0
}

/// Credentials as they are stored.
#[derive(Clone, Debug)]
pub struct Sealed {
    pub ciphertext: Vec<u8>,
    pub nonce: Vec<u8>,
    pub key_version: i32,
}

/// What happens to the stored credentials when a profile is saved.
#[derive(Clone, Debug)]
pub enum Credentials {
    Keep,
    Remove,
    Replace(Sealed),
}

#[derive(Clone, Debug)]
pub struct ProfileChange {
    pub enabled: bool,
    /// Empty keeps the address it has.
    pub endpoint: String,
    /// JSON, kept as it was sent.
    pub configuration: String,
    pub credentials: Credentials,
}

/// The protocols a profile can be made for.
pub async fn adapters() -> Result<Vec<Adapter>> {
    db::query!(
        "SELECT id, code, name, state, driver_key, schema_version, created_at, updated_at
         FROM own_portal.adapters WHERE state = 'ready' ORDER BY code"
    )
    .select_as()
    .await
}

/// The code of an adapter that a profile can be made for.
pub async fn adapter_code(id: i64) -> Result<Option<String>> {
    db::query!("SELECT code FROM own_portal.adapters WHERE id = {id} AND state = 'ready'")
        .scalar()
        .await
}

/// The profiles of a supplier.
pub async fn of_supplier(supplier_id: i64) -> Result<Vec<Profile>> {
    let with_accounts = TextArray(ADAPTERS_WITH_ACCOUNTS);
    db::query!(
        "SELECT p.id, p.supplier_id, p.adapter_id, a.code AS adapter_code, p.enabled,
                coalesce(p.endpoint, '') AS endpoint, p.configuration, p.secret_ciphertext IS NOT NULL AS configured,
                coalesce(p.secret_key_version, 0) AS secret_key_version,
                a.code = ANY({with_accounts}::text[]) AS takes_accounts, p.created_at, p.updated_at
         FROM own_portal.supplier_adapter_profiles p
         JOIN own_portal.adapters a ON a.id = p.adapter_id
         WHERE p.supplier_id = {supplier_id}
         ORDER BY a.code"
    )
    .select_as()
    .await
}

/// Writes the one profile that a supplier has over an adapter.
pub async fn save(supplier_id: i64, adapter_id: i64, change: &ProfileChange, actor: &str) -> Result<()> {
    let (is_replaced, sealed) = match &change.credentials {
        Credentials::Keep => (false, None),
        Credentials::Remove => (true, None),
        Credentials::Replace(sealed) => (true, Some(sealed)),
    };
    let ciphertext = sealed.map(|sealed| &*sealed.ciphertext);
    let nonce = sealed.map(|sealed| &*sealed.nonce);
    let key_version = sealed.map(|sealed| sealed.key_version);
    db::query!(
        "INSERT INTO own_portal.supplier_adapter_profiles AS p (supplier_id, adapter_id, enabled, endpoint,
             configuration, secret_ciphertext, secret_nonce, secret_key_version, created_by, updated_by)
         VALUES ({supplier_id}, {adapter_id}, {change.enabled}, nullif(btrim({change.endpoint}), ''),
             {change.configuration}::jsonb, {ciphertext}::bytea, {nonce}::bytea, {key_version}::int, {actor}, {actor})
         ON CONFLICT (supplier_id, adapter_id) DO UPDATE SET
             enabled = excluded.enabled, endpoint = coalesce(excluded.endpoint, p.endpoint),
             configuration = excluded.configuration,
             secret_ciphertext = CASE WHEN {is_replaced} THEN excluded.secret_ciphertext ELSE p.secret_ciphertext END,
             secret_nonce = CASE WHEN {is_replaced} THEN excluded.secret_nonce ELSE p.secret_nonce END,
             secret_key_version =
                 CASE WHEN {is_replaced} THEN excluded.secret_key_version ELSE p.secret_key_version END,
             updated_by = {actor}, updated_at = now()"
    )
    .insert()
    .await?;
    Ok(())
}

/// The sealed credentials of one profile.
#[derive(Clone, Debug, db::FromRow)]
pub struct SealedProfile {
    pub profile_id: i64,
    pub adapter_id: i64,
    pub adapter_code: String,
    pub ciphertext: Vec<u8>,
    pub nonce: Vec<u8>,
}

/// The sealed credentials of every profile of a supplier that has some.
pub async fn sealed(organization_id: i64, supplier_id: i64) -> Result<Vec<SealedProfile>> {
    db::query!(
        "SELECT p.id AS profile_id, p.adapter_id, a.code AS adapter_code, p.secret_ciphertext AS ciphertext,
                p.secret_nonce AS nonce
         FROM own_portal.supplier_adapter_profiles p
         JOIN own_portal.suppliers s ON s.id = p.supplier_id
         JOIN own_portal.adapters a ON a.id = p.adapter_id
         WHERE p.supplier_id = {supplier_id} AND s.organization_id = {organization_id}
           AND p.secret_ciphertext IS NOT NULL AND p.secret_nonce IS NOT NULL
         ORDER BY a.code"
    )
    .select_as()
    .await
}

/// Notes that somebody read the credentials of a profile: the names of the fields, never a value.
pub async fn note_read(
    organization_id: i64,
    supplier_id: i64,
    profile_id: i64,
    fields: &[String],
    actor: &str,
) -> Result<()> {
    let fields = TextArray(fields);
    db::query!(
        "INSERT INTO own_portal.supplier_credential_read_audit
             (actor_id, organization_id, supplier_id, profile_id, field_names)
         VALUES ({actor}, {organization_id}, {supplier_id}, {profile_id}, {fields}::text[])"
    )
    .insert()
    .await?;
    Ok(())
}
