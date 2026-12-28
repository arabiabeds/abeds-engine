//! A supplier's hotel that was put into the wrong hotel of ours is taken out again.

use abeds_db::Result;
use abeds_db::canonical_splits::{self, Refusal, Split};
use abeds_foundation::error::{ApiError, Code};
use laravel::db;
use serde::Serialize;

use crate::{invalid, refused};

const LONGEST_REASON: usize = 500;

#[derive(Debug, Serialize)]
pub struct Detachment {
    pub property_id: String,
    #[serde(flatten)]
    pub split: Split,
}

/// Gives the supplier's hotel `property_id` a hotel of its own, on behalf of `by`.
pub async fn detach(property_id: &str, reason: &str, by: &str) -> Result<Detachment> {
    let (property_id, reason) = (property_id.trim(), reason.trim());
    if property_id.is_empty() {
        return Err(invalid("property_id", "property_id is required"));
    }
    if reason.chars().count() > LONGEST_REASON {
        let message = format!("reason must be at most {LONGEST_REASON} characters");
        return Err(invalid("reason", message));
    }
    let split = db::transaction(async |tx| canonical_splits::detach(tx, property_id, reason, by).await).await?;
    let split = split.map_err(|refusal| {
        refused(match refusal {
            Refusal::NotMapped => ApiError::not_found("no canonical hotel holds this property"),
            Refusal::OnlyMember => ApiError::new(
                Code::RuleViolation,
                "this property is the only member of its canonical hotel; there is nothing to detach it from",
            ),
        })
    })?;
    tracing::info!(by, property_id, ?split, "a supplier's hotel got a hotel of its own");
    Ok(Detachment {
        property_id: property_id.to_owned(),
        split,
    })
}
