//! How the queue of the pairs of destinations shows them.

use laravel::Result;
use laravel::db;
use serde::Serialize;

use crate::text_array::TextArray;

/// A destination, with the supplier's region that it presents.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, db::FromRow)]
pub struct Place {
    pub destination_id: String,
    pub region_id: String,
    pub supplier_code: String,
    #[serde(rename = "type")]
    pub kind: String,
    /// As an operator corrected it.
    pub name: String,
    pub name_full: String,
    pub country_code: String,
}

/// These destinations, as far as they are still there, in no particular order.
pub async fn places(ids: &[&str]) -> Result<Vec<Place>> {
    let ids = TextArray(ids);
    db::query!(
        "SELECT d.destination_id, coalesce(d.primary_region_id, '') AS region_id,
                coalesce(g.supplier_code, '') AS supplier_code, coalesce(g.type, '') AS kind,
                coalesce(e.name, '') AS name, coalesce(e.name_full, '') AS name_full,
                coalesce(e.country_code, '') AS country_code
         FROM own_portal.destinations d
         JOIN own_portal.destination_effective e ON e.destination_id = d.destination_id
         LEFT JOIN own_portal.regions g ON g.region_id = d.primary_region_id
         WHERE d.destination_id = ANY({ids}::text[])"
    )
    .select_as()
    .await
}
