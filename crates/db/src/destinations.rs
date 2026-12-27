//! What a place is called and where it is: `regions`, their overrides and aliases, and the
//! `destinations` they belong to.
//!
//! A region is a supplier's; a destination is ours and holds the geometry. An operator's override of
//! a name, an outline or a centre always wins over what the supplier sent.

use laravel::Result;
use laravel::db;

/// What a destination text names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NamedPlace {
    Region {
        region_id: String,
        label: String,
    },
    /// A city as our properties spell it.
    City {
        city: String,
        label: String,
    },
    /// A supplier property, named by its id.
    Property {
        property_id: String,
        label: String,
    },
}

/// How a destination's hotels are found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    /// The hotels inside its outline.
    Outline,
    /// It has no outline, so the hotels around its centre.
    Radius,
}

/// The destination of a region.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegionDestination {
    pub destination_id: String,
    /// `None` when we know neither an outline nor a centre. That is a gap in our geography, common
    /// for stations and sights, and must not be answered as "no hotels there".
    pub shape: Option<Shape>,
    pub label: String,
}

/// Finds what `text` names, ignoring case: an operator's alias, then a region, a city, a property id.
/// `None` when it names nothing we know as a whole; it may still be a part of a hotel's name.
pub async fn find_by_name(text: &str) -> Result<Option<NamedPlace>> {
    #[derive(db::FromRow)]
    struct Region {
        region_id: String,
        label: String,
    }
    #[derive(db::FromRow)]
    struct City {
        city: String,
        country_code: String,
    }

    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }

    let alias: Option<Region> = db::query!(
        "SELECT g.region_id, coalesce(o.name_full, g.name_full, o.name, g.name) AS label
         FROM own_portal.region_aliases a
         JOIN own_portal.regions g ON g.region_id = a.region_id
         LEFT JOIN own_portal.region_overrides o ON o.region_id = g.region_id
         WHERE a.alias_norm = lower(btrim({text}))
         LIMIT 1"
    )
    .select_one_as()
    .await?;

    // Two suppliers call many places the same, and one of them sends no geometry at all, so a region
    // we can locate comes first. One we cannot is still the answer when it is the only one.
    //
    // Three selects and not one with OR: an OR over two tables cannot use an index, and every search
    // by name would read all regions.
    let region = match alias {
        Some(region) => Some(region),
        None => {
            db::query!(
                "WITH matched AS (
                     SELECT g.region_id, g.name, g.name_full FROM own_portal.regions g
                     WHERE lower(g.name) = lower({text})
                     UNION ALL
                     SELECT g.region_id, g.name, g.name_full FROM own_portal.regions g
                     WHERE lower(g.name_full) = lower({text})
                     UNION ALL
                     SELECT g.region_id, g.name, g.name_full FROM own_portal.regions g
                     JOIN own_portal.region_overrides ov ON ov.region_id = g.region_id
                     WHERE lower(ov.name) = lower({text}) OR lower(ov.name_full) = lower({text})
                 )
                 SELECT g.region_id, coalesce(o.name_full, g.name_full, o.name, g.name) AS label
                 FROM matched g
                 LEFT JOIN own_portal.region_overrides o ON o.region_id = g.region_id
                 LEFT JOIN own_portal.destination_members dm ON dm.region_id = g.region_id
                 LEFT JOIN own_portal.destination_effective de ON de.destination_id = dm.destination_id
                 ORDER BY (de.geom IS NOT NULL OR de.centre IS NOT NULL) DESC NULLS LAST, length(g.name), g.region_id
                 LIMIT 1"
            )
            .select_one_as()
            .await?
        }
    };
    if let Some(Region { region_id, label }) = region {
        return Ok(Some(NamedPlace::Region { region_id, label }));
    }

    let city: Option<City> = db::query!(
        "SELECT city, coalesce(country_code, '') AS country_code
         FROM own_portal.properties p
         WHERE lower(p.city) = lower({text})
         LIMIT 1"
    )
    .select_one_as()
    .await?;
    if let Some(City { city, country_code }) = city {
        let label = if country_code.is_empty() {
            city.clone()
        } else {
            format!("{city}, {country_code}")
        };
        return Ok(Some(NamedPlace::City { city, label }));
    }

    let label = db::query!("SELECT name FROM own_portal.properties WHERE property_id = {text}")
        .scalar::<String>()
        .await?;
    Ok(label.map(|label| NamedPlace::Property {
        property_id: text.to_owned(),
        label,
    }))
}

/// The destination a region belongs to, or `None` when it belongs to none.
pub async fn of_region(region_id: &str) -> Result<Option<RegionDestination>> {
    #[derive(db::FromRow)]
    struct Row {
        destination_id: String,
        has_outline: bool,
        has_centre: bool,
        label: String,
    }

    let row: Option<Row> = db::query!(
        "SELECT de.destination_id, de.geom IS NOT NULL AS has_outline, de.centre IS NOT NULL AS has_centre,
                coalesce(nullif(coalesce(o.name_full, g.name_full, o.name, g.name), ''), o.name, g.name) AS label
         FROM own_portal.destination_members dm
         JOIN own_portal.destination_effective de ON de.destination_id = dm.destination_id
         JOIN own_portal.regions g ON g.region_id = dm.region_id
         LEFT JOIN own_portal.region_overrides o ON o.region_id = g.region_id
         WHERE dm.region_id = {region_id}"
    )
    .select_one_as()
    .await?;
    Ok(row.map(|row| RegionDestination {
        destination_id: row.destination_id,
        shape: match (row.has_outline, row.has_centre) {
            (true, _) => Some(Shape::Outline),
            (false, true) => Some(Shape::Radius),
            (false, false) => None,
        },
        label: row.label,
    }))
}
