//! `own_portal.image_cdn_allowlist` and `own_portal.image_cdn_usage_daily`: which addresses may load the photos that
//! partners get from us, and how much each of them loads.
//!
//! Whoever serves the photos reads the list again every 30 seconds and adds to the counters every minute. Both services can
//! do it at once.

use abeds_foundation::json;
use jiff::Timestamp;
use laravel::Result;
use laravel::db;
use serde::Serialize;

/// A range of addresses that may load photos.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct AllowedRange {
    pub id: i64,
    pub cidr: String,
    /// Who the addresses belong to.
    pub label: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub client_id: String,
    pub enabled: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub created_by: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// What has to be added to the counters of one address on one day, with one outcome.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Visits {
    /// Such as `2026-12-26`, in UTC.
    pub day: String,
    pub client_ip: String,
    /// The range that let the address in, or zero when none did.
    pub allowlist_id: i64,
    pub outcome: &'static str,
    pub requests: i64,
    pub bytes: i64,
}

/// What one address loaded on one day, with one outcome.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Usage {
    pub day: String,
    pub client_ip: String,
    /// The range that let the address in, or zero when none did.
    #[serde(skip_serializing_if = "is_zero")]
    pub allowlist_id: i64,
    /// Empty when the range is gone.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    pub outcome: String,
    pub requests: i64,
    pub bytes: i64,
}

pub async fn allowed() -> Result<Vec<AllowedRange>> {
    db::query!(
        "SELECT id, cidr::text, label, coalesce(client_id, '') AS client_id, enabled, created_by, created_at, updated_at
         FROM own_portal.image_cdn_allowlist
         ORDER BY id"
    )
    .select_as()
    .await
}

/// Fails with a [unique violation](db::is_unique_violation) when the range is on the list already.
pub async fn allow(cidr: &str, label: &str, client_id: &str, by: &str) -> Result<AllowedRange> {
    let added: Option<AllowedRange> = db::query!(
        "INSERT INTO own_portal.image_cdn_allowlist (cidr, label, client_id, created_by)
         VALUES ({cidr}::text::cidr, {label}, nullif({client_id}, ''), {by})
         RETURNING id, cidr::text, label, coalesce(client_id, '') AS client_id, enabled, created_by, created_at, updated_at"
    )
    .select_one_as()
    .await?;
    Ok(added.expect("INSERT … RETURNING answers with its row"))
}

/// `None` when there is no such range.
pub async fn set_enabled(id: i64, is_enabled: bool) -> Result<Option<AllowedRange>> {
    db::query!(
        "UPDATE own_portal.image_cdn_allowlist SET enabled = {is_enabled}, updated_at = now()
         WHERE id = {id}
         RETURNING id, cidr::text, label, coalesce(client_id, '') AS client_id, enabled, created_by, created_at, updated_at"
    )
    .select_one_as()
    .await
}

/// Says whether there was such a range.
pub async fn forget(id: i64) -> Result<bool> {
    let deleted = db::query!("DELETE FROM own_portal.image_cdn_allowlist WHERE id = {id}");
    Ok(deleted.delete().await? > 0)
}

/// Adds to the counters. No two of the visits may be about the same address, day, range and outcome.
pub async fn count(visits: &[Visits]) -> Result<()> {
    let visits = json::to_raw(&visits)?.get().to_owned();
    db::query!(
        "INSERT INTO own_portal.image_cdn_usage_daily AS u (day, client_ip, allowlist_id, outcome, requests, bytes)
         SELECT v.day, v.client_ip, v.allowlist_id, v.outcome, v.requests, v.bytes
         FROM jsonb_to_recordset({visits}::text::jsonb) AS v (
             day date, client_ip text, allowlist_id bigint, outcome text, requests bigint, bytes bigint)
         ON CONFLICT (day, client_ip, allowlist_id, outcome) DO UPDATE
            SET requests = u.requests + excluded.requests, bytes = u.bytes + excluded.bytes, updated_at = now()"
    )
    .statement()
    .await?;
    Ok(())
}

/// The counters of today and the `days` before it, the newest first. A day is one in UTC.
pub async fn usage(days: i32) -> Result<Vec<Usage>> {
    db::query!(
        "SELECT to_char(u.day, 'YYYY-MM-DD') AS day, btrim(u.client_ip) AS client_ip, u.allowlist_id,
             coalesce(a.label, '') AS label, u.outcome, u.requests, u.bytes
         FROM own_portal.image_cdn_usage_daily u
         LEFT JOIN own_portal.image_cdn_allowlist a ON a.id = u.allowlist_id
         WHERE u.day >= (now() AT TIME ZONE 'UTC')::date - {days}::int
         ORDER BY u.day DESC, u.requests DESC, u.client_ip, u.allowlist_id, u.outcome"
    )
    .select_as()
    .await
}

fn is_zero(id: &i64) -> bool {
    *id == 0
}
