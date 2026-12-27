//! How right the matching is, measured against a list of hotels that are known to be the same. The measurement is a tool of
//! the matching itself; here is only its last result.

use jiff::Timestamp;
use laravel::Result;
use laravel::db;
use serde::Serialize;
use serde_json::value::RawValue;

use abeds_foundation::json;

#[derive(Debug, Serialize, db::FromRow)]
pub struct MatchingAudit {
    pub id: i64,
    #[serde(serialize_with = "json::whole_seconds")]
    pub run_at: Timestamp,
    /// Which share of the merged pairs is right.
    pub precision: f64,
    /// Which share of the pairs that could have been found is merged.
    pub recall: f64,
    pub achievable: i32,
    pub merged: i32,
    pub agree: i32,
    pub disagree: i32,
    #[db(json)]
    pub report: Box<RawValue>,
}

/// `None` before the first measurement, which is not the same as a precision of nothing.
pub async fn latest() -> Result<Option<MatchingAudit>> {
    db::query!(
        "SELECT id, run_at, precision::float8 AS precision, recall::float8 AS recall, achievable, merged, agree, disagree,
                report
         FROM own_portal.matching_audits
         ORDER BY run_at DESC, id DESC
         LIMIT 1"
    )
    .select_one_as()
    .await
}
