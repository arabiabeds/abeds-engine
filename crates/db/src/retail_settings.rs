//! `own_portal.retail_settings`: what an operator set for the retail site.

use std::collections::HashMap;

use laravel::Result;
use laravel::db::{self, Transaction};

/// Every setting that is stored, as the text it is stored as. Whoever reads one decides what a text that makes no
/// sense counts as.
pub async fn all() -> Result<HashMap<String, String>> {
    let settings: Vec<(String, String)> = db::query!("SELECT key, value FROM own_portal.retail_settings")
        .select_as()
        .await?;
    Ok(settings.into_iter().collect())
}

pub async fn write(tx: &mut Transaction<'_>, key: &str, value: &str, actor: &str) -> Result<()> {
    db::query!(
        tx,
        "INSERT INTO own_portal.retail_settings (key, value, updated_by, updated_at)
         VALUES ({key}, {value}, {actor}, now())
         ON CONFLICT (key) DO UPDATE
             SET value = excluded.value, updated_by = excluded.updated_by, updated_at = excluded.updated_at"
    )
    .insert()
    .await?;
    Ok(())
}
