//! `own_portal.destination_polygon_parts`: destination outlines cut into small pieces.
//!
//! Testing every hotel against a country's outline checks tens of thousands of corners for each one.
//! Against pieces with few corners the spatial index does the work. The table is a cache: the first
//! search of a destination cuts its outline, and a trigger drops the pieces when the outline changes.

use laravel::Result;
use laravel::db;

/// The most corners a piece may have. It decides what a search costs and never what it finds: the
/// pieces cover exactly the outline. The Go service cuts with the same number.
pub(crate) const MAX_CORNERS: i32 = 128;

/// Cuts a destination's outline unless another search did it first. `false` when there are no pieces
/// afterwards; the search answers without them, only slower.
pub(crate) async fn build(destination_id: &str) -> bool {
    match try_build(destination_id).await {
        Ok(built) => built,
        Err(error) => {
            tracing::warn!(destination_id, %error, "cannot cut a destination's outline; its searches stay slow");
            false
        }
    }
}

async fn try_build(destination_id: &str) -> Result<bool> {
    db::transaction(async |tx| {
        // The lock comes first and lasts until the commit. Without it an outline could be replaced
        // while it is cut: the trigger would not see our pieces yet, and those of the old outline
        // would stay for good. It also makes a second builder wait and find the work done.
        db::query!(
            tx,
            "SELECT 1 FROM own_portal.destinations WHERE destination_id = {destination_id} FOR NO KEY UPDATE"
        )
        .statement()
        .await?;
        let exist = db::query!(
            tx,
            "SELECT EXISTS (SELECT 1 FROM own_portal.destination_polygon_parts WHERE destination_id = {destination_id})"
        )
        .scalar::<bool>()
        .await?;
        if exist == Some(true) {
            return Ok(true);
        }
        let built = db::query!(
            tx,
            "INSERT INTO own_portal.destination_polygon_parts (destination_id, part_no, part)
             SELECT {destination_id}, row_number() OVER (), s.part
             FROM (SELECT ST_Subdivide(geom::geometry, {MAX_CORNERS}::int) AS part
                   FROM own_portal.destination_effective
                   WHERE destination_id = {destination_id}) s"
        )
        .update()
        .await?;
        Ok(built > 0)
    })
    .await
}
