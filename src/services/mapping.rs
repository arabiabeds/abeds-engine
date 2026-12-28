//! Keeps the numbers of the mapping workbench fresh.

use abeds_db::canonical_merges::Entity;
use abeds_db::mapping_stats;

/// Counts how many hotels and rooms are mapped, unless either service has done so in the last hours.
pub async fn count_when_due() -> laravel::Result<()> {
    for entity in [Entity::Hotel, Entity::Room] {
        if mapping_stats::are_due(entity).await? {
            mapping_stats::compute(entity).await?;
        }
    }
    Ok(())
}
