//! `own_portal.retail_agency_logos`: the picture an agency has on its documents.

use laravel::Result;
use laravel::db;

#[derive(Clone, Debug, db::FromRow)]
pub struct Logo {
    /// `image/png` or `image/jpeg`.
    pub content_type: String,
    pub data: Vec<u8>,
}

/// The agency's own logo.
pub async fn find(agency_id: i64) -> Result<Option<Logo>> {
    db::query!("SELECT content_type, data FROM own_portal.retail_agency_logos WHERE agency_id = {agency_id}")
        .select_one_as()
        .await
}

/// The agency's own logo, or that of the nearest agency above it that has one.
pub async fn nearest(agency_id: i64) -> Result<Option<Logo>> {
    db::query!(
        "SELECT l.content_type, l.data FROM own_portal.retail_agency_closure c
         JOIN own_portal.retail_agency_logos l ON l.agency_id = c.ancestor_id
         WHERE c.descendant_id = {agency_id} ORDER BY c.depth LIMIT 1"
    )
    .select_one_as()
    .await
}

/// Replaces the one it has.
pub async fn store(agency_id: i64, logo: &Logo, actor: &str) -> Result<()> {
    let Logo { content_type, data } = logo;
    db::query!(
        "INSERT INTO own_portal.retail_agency_logos (agency_id, content_type, data, updated_by)
         VALUES ({agency_id}, {content_type}, {data}, {actor})
         ON CONFLICT (agency_id) DO UPDATE
         SET content_type = EXCLUDED.content_type, data = EXCLUDED.data, updated_at = now(),
             updated_by = EXCLUDED.updated_by"
    )
    .insert()
    .await?;
    Ok(())
}

pub async fn delete(agency_id: i64) -> Result<()> {
    db::query!("DELETE FROM own_portal.retail_agency_logos WHERE agency_id = {agency_id}")
        .delete()
        .await?;
    Ok(())
}
