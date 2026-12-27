//! The building that a property stands in.
//!
//! Two records in one building are one hotel more often than two that are merely near each other. The database works out the
//! geometry, see [`open_buildings::assign`].

use std::io::BufRead;

use abeds_db::open_buildings::{self, Footprint};
use abeds_db::{Error, Result};
use serde::Serialize;

use super::{Imported, Survey, import};
use crate::csv::Row;

/// How many properties one statement looks at.
const CHUNK: usize = 500;

/// What a job has found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct BuildingTally {
    /// Those that it was asked to look at, also when it has looked at them before.
    pub properties: usize,
    pub inside: usize,
    pub nearest: usize,
    pub none: usize,
}

/// Reads the buildings out of an export of the open map: `scripts/overture` makes it.
pub async fn import_buildings(file: impl BufRead, progress: &(dyn Fn(&Imported) + Sync)) -> Result<Imported> {
    import(
        file,
        &["id", "wkt"],
        footprint,
        async |footprints| open_buildings::import(footprints).await,
        progress,
    )
    .await
}

/// `None` for a building without an outline. A number that cannot be read is one that the map does not know.
fn footprint(row: &Row<'_>) -> Option<Footprint> {
    let (id, outline) = (row.get("id"), row.get("wkt"));
    let is_area = outline.starts_with("POLYGON") || outline.starts_with("MULTIPOLYGON");
    (!id.is_empty() && is_area && !outline.ends_with("EMPTY")).then(|| Footprint {
        building_id: id.to_owned(),
        outline: outline.to_owned(),
        height: row.get("height").parse().ok().filter(|height: &f64| height.is_finite()),
        floors: row.get("num_floors").parse().ok(),
        name: row.get("name").to_owned(),
    })
}

/// Finds the building of each property. It leaves out those that were looked at after the last import: nothing can have
/// changed.
pub async fn find_buildings(survey: &Survey, progress: &(dyn Fn(&BuildingTally) + Sync)) -> Result<BuildingTally> {
    let newest = open_buildings::newest().await?;
    let newest = newest.ok_or_else(|| Error::msg("there are no buildings yet: evidence:import-buildings adds them"))?;
    let since = (!survey.again).then_some(newest);
    let properties = survey.among.ids().await?;
    let mut tally = BuildingTally {
        properties: properties.len(),
        ..BuildingTally::default()
    };
    for ids in properties.chunks(CHUNK) {
        let left = survey.left(tally.inside + tally.nearest + tally.none);
        if left == Some(0) {
            break;
        }
        for method in open_buildings::assign(ids, since, left).await? {
            match method.as_str() {
                "inside" => tally.inside += 1,
                "nearest" => tally.nearest += 1,
                _ => tally.none += 1,
            }
        }
        progress(&tally);
    }
    Ok(tally)
}
