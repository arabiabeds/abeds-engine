//! The hotels a search asks for prices, and the supplier properties behind them.
//!
//! A search turns its place into a list of our own hotels here; no supplier is ever asked what lies
//! where. The list is capped, and suppliers price what is on it and nothing else, so the order
//! decides which hotels a large destination offers at all:
//!
//! - Every city gives its nearest hotel before any city gives its second. By distance alone a search
//!   for a country would return one city: the one around the country's centre.
//! - A map viewport is small and ordered by distance from its middle.
//!
//! Outlines and points are compared in the plane and distances are measured on the globe. Cut into
//! pieces and read as shapes on the globe, an outline would have gaps along the cuts.
//!
//! `suppliers` limits a selection to hotels that one of them sells, before the cap is applied.
//! `None` means every supplier and an empty list means none, so a caller that is allowed nothing
//! finds nothing. The codes are in lower case.

use laravel::Result;
use laravel::db::{self, FromRow as _, Query, Row};

use crate::destinations::Shape;
use crate::outline_parts;
use crate::text_array::TextArray;

/// One of our hotels. Its own fields only fill what the property that wins its price leaves empty.
#[derive(Clone, Debug, PartialEq, db::FromRow)]
pub struct Hotel {
    pub hotel_id: String,
    pub name: String,
    pub city: String,
    pub country_code: String,
    /// 0 and 0 together mean that the position is unknown.
    pub latitude: f64,
    pub longitude: f64,
    /// 0 means unknown.
    pub star_rating: f64,
}

/// The hotels selected for a place.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selection {
    pub hotels: Vec<Hotel>,
    /// How many hotels the place holds. More than `hotels` when the cap cut some off.
    pub inside: usize,
}

/// The most hotels one selection returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Cap(i64);

impl Cap {
    const DEFAULT: i64 = 1000;
    /// Every hotel costs supplier calls and memory, so no setting and no request goes beyond this.
    const MAX: i64 = 5000;

    /// `wanted` within the limits; 0 and less stand for the default.
    #[must_use]
    pub fn new(wanted: i64) -> Self {
        Self(if wanted <= 0 {
            Self::DEFAULT
        } else {
            wanted.min(Self::MAX)
        })
    }

    #[must_use]
    pub fn get(self) -> usize {
        self.0 as usize
    }
}

/// A supplier property that stands for one of our hotels.
#[derive(Clone, Debug, PartialEq, Eq, db::FromRow)]
pub struct Member {
    pub hotel_id: String,
    /// Unique across suppliers. The supplier's own code is not, and only its integration knows it.
    pub property_id: String,
    /// The property the hotel shows as long as no member wins its price.
    pub is_primary: bool,
    /// 0, 0 and empty for a property without a supplier. It is kept, so that the search can report it.
    pub supplier_id: i64,
    pub supplier_organization_id: i64,
    pub supplier_code: String,
    /// In upper case; empty when neither the property nor the hotel has one.
    pub country_code: String,
}

/// A selection for every supplier, and the one for some, which takes their codes as its last
/// parameter. Two statements, because a condition that may be switched off costs the index.
struct Select {
    all: &'static str,
    of_suppliers: &'static str,
}

impl Select {
    fn query(
        &self,
        suppliers: Option<&[String]>,
        bind: impl FnOnce(Query<'static>) -> Query<'static>,
    ) -> Result<Query<'static>> {
        let connection = db::default_connection()?;
        Ok(match suppliers {
            None => bind(connection.query(self.all)),
            Some(codes) => bind(connection.query(self.of_suppliers)).bind(&TextArray(codes)),
        })
    }

    async fn run(
        &self,
        suppliers: Option<&[String]>,
        bind: impl FnOnce(Query<'static>) -> Query<'static>,
    ) -> Result<Selection> {
        selection(&self.query(suppliers, bind)?.select().await?)
    }
}

fn selection(rows: &[Row]) -> Result<Selection> {
    let inside = rows.first().map(|row| row.try_get("inside")).transpose()?.unwrap_or(0);
    if inside == 0 {
        return Ok(Selection::default());
    }
    Ok(Selection {
        inside,
        hotels: rows.iter().map(Hotel::from_row).collect::<Result<_>>()?,
    })
}

// Macros instead of constants, because `concat!` takes literals only and a statement must be static
// text. `$of_suppliers` is empty or `sold_by!`, with the number of the parameter.
macro_rules! select {
    ($statement:ident, $codes:literal) => {
        Select {
            all: $statement!(""),
            of_suppliers: $statement!(sold_by!($codes)),
        }
    };
}

macro_rules! sold_by {
    ($codes:literal) => {
        concat!(
            " AND EXISTS (SELECT 1 FROM own_portal.hotel_members sm
                          JOIN own_portal.properties sp ON sp.property_id = sm.property_id
                          JOIN own_portal.suppliers ss ON ss.id = sp.supplier_id
                          WHERE sm.hotel_id = h.hotel_id AND ss.code = ANY(",
            $codes,
            "::text[]))"
        )
    };
}

macro_rules! columns {
    ($hotel:literal) => {
        concat!(
            $hotel,
            ".hotel_id, coalesce(",
            $hotel,
            ".name, '') AS name, coalesce(",
            $hotel,
            ".city, '') AS city,
             coalesce(",
            $hotel,
            ".country_code, '') AS country_code, coalesce(",
            $hotel,
            ".latitude, 0)::float8 AS latitude,
             coalesce(",
            $hotel,
            ".longitude, 0)::float8 AS longitude, coalesce(",
            $hotel,
            ".star_rating, 0)::float8 AS star_rating"
        )
    };
}

macro_rules! measured {
    ($centre:literal) => {
        concat!(
            "h.hotel_id, h.name, h.city, h.country_code, h.latitude, h.longitude, h.star_rating, ST_Distance(h.geog, ",
            $centre,
            ") AS distance_m"
        )
    };
}

/// The end of a statement whose `inside` holds the measured hotels of a place: each city's nearest
/// first.
macro_rules! city_by_city {
    ($cap:literal) => {
        city_by_city!($cap, "", "ranked r")
    };
    ($cap:literal, $more_columns:literal, $from:literal) => {
        concat!(
            "ranked AS (
                 SELECT *, row_number() OVER (PARTITION BY country_code, city
                                              ORDER BY distance_m, star_rating DESC NULLS LAST, hotel_id) AS city_rank
                 FROM inside
             )
             SELECT ",
            columns!("r"),
            ", count(r.hotel_id) OVER () AS inside",
            $more_columns,
            " FROM ",
            $from,
            " ORDER BY r.city_rank, r.distance_m, r.star_rating DESC NULLS LAST, r.hotel_id
             LIMIT ",
            $cap
        )
    };
}

/// The hotels in `parts`. One on a cut lies in two pieces, hence DISTINCT. The destination stays out
/// of the join: a joined geometry is no constant to the planner, and it would read every hotel there
/// is.
macro_rules! in_parts {
    ($of_suppliers:expr, $end:expr) => {
        concat!(
            "inside AS (
                 SELECT DISTINCT ",
            measured!("(SELECT ref FROM d)"),
            " FROM parts p JOIN own_portal.hotels h ON ST_Covers(p.part, h.geog::geometry)
                 WHERE true",
            $of_suppliers,
            "), ",
            $end
        )
    };
}

/// Says beside the hotels whether the outline is cut at all, in one row without a hotel when there is
/// none. Asked in a second statement, that could already be true for pieces another search has stored
/// since, and this one would report a destination without hotels.
macro_rules! by_parts {
    ($of_suppliers:expr) => {
        concat!(
            "WITH d AS (
                 SELECT coalesce(centre, ST_PointOnSurface(geom::geometry)::geography) AS ref
                 FROM own_portal.destination_effective WHERE destination_id = $1
             ),
             parts AS NOT MATERIALIZED (
                 SELECT part FROM own_portal.destination_polygon_parts WHERE destination_id = $1
             ), ",
            in_parts!(
                $of_suppliers,
                city_by_city!(
                    "$2",
                    ", c.is_cut",
                    "(SELECT EXISTS (SELECT 1 FROM parts) AS is_cut) c LEFT JOIN ranked r ON true"
                )
            )
        )
    };
}

macro_rules! by_outline {
    ($of_suppliers:expr) => {
        concat!(
            "WITH d AS (
                 SELECT geom::geometry AS outline, coalesce(centre, ST_PointOnSurface(geom::geometry)::geography) AS ref
                 FROM own_portal.destination_effective WHERE destination_id = $1
             ),
             parts AS MATERIALIZED (SELECT ST_Subdivide(outline, $3::int) AS part FROM d), ",
            in_parts!($of_suppliers, city_by_city!("$2"))
        )
    };
}

macro_rules! by_radius {
    ($of_suppliers:expr) => {
        concat!(
            "WITH d AS (
                 SELECT centre, search_radius_m FROM own_portal.destination_effective WHERE destination_id = $1
             ),
             inside AS (
                 SELECT ",
            measured!("(SELECT centre FROM d)"),
            " FROM own_portal.hotels h
                 WHERE ST_DWithin(h.geog, (SELECT centre FROM d), (SELECT search_radius_m FROM d))",
            $of_suppliers,
            "), ",
            city_by_city!("$2")
        )
    };
}

macro_rules! by_point {
    ($of_suppliers:expr) => {
        concat!(
            "WITH inside AS (
                 SELECT ",
            measured!("$1::geography"),
            " FROM own_portal.hotels h WHERE ST_DWithin(h.geog, $1::geography, $2::float8)",
            $of_suppliers,
            "), ",
            city_by_city!("$3")
        )
    };
}

macro_rules! by_viewport {
    ($of_suppliers:expr) => {
        concat!(
            "WITH inside AS (
                 SELECT ",
            measured!("$1::geography"),
            " FROM own_portal.hotels h
                 WHERE h.geog::geometry && ST_MakeEnvelope($2::float8, $3::float8, $4::float8, $5::float8, 4326)",
            $of_suppliers,
            ")
             SELECT ",
            columns!("i"),
            ", count(*) OVER () AS inside
             FROM inside i
             ORDER BY i.distance_m, i.star_rating DESC NULLS LAST, i.hotel_id
             LIMIT $6"
        )
    };
}

/// Two selects and not one with OR, so that each uses its own index.
macro_rules! by_id {
    ($of_suppliers:expr) => {
        concat!(
            "SELECT ",
            columns!("h"),
            " FROM own_portal.hotels h WHERE h.hotel_id = ANY($1::text[])",
            $of_suppliers,
            " UNION SELECT ",
            columns!("h"),
            " FROM own_portal.hotel_members m JOIN own_portal.hotels h ON h.hotel_id = m.hotel_id
             WHERE m.property_id = ANY($1::text[])",
            $of_suppliers,
            " ORDER BY 1 LIMIT $2"
        )
    };
}

macro_rules! by_property {
    ($of_suppliers:expr) => {
        concat!(
            "SELECT DISTINCT ",
            columns!("h"),
            " FROM own_portal.hotel_members m JOIN own_portal.hotels h ON h.hotel_id = m.hotel_id
             WHERE m.property_id = ANY($1::text[])",
            $of_suppliers,
            " ORDER BY 1"
        )
    };
}

/// The hotels of a destination.
pub async fn in_destination(
    destination_id: &str,
    shape: Shape,
    cap: Cap,
    suppliers: Option<&[String]>,
) -> Result<Selection> {
    const BY_PARTS: Select = select!(by_parts, "$3");
    const BY_OUTLINE: Select = select!(by_outline, "$4");
    const BY_RADIUS: Select = select!(by_radius, "$3");

    if shape == Shape::Radius {
        return BY_RADIUS
            .run(suppliers, |query| query.bind(destination_id).bind(cap.0))
            .await;
    }

    // Twice, because the first search of a destination finds no pieces and cuts them.
    for _ in 0..2 {
        let rows = BY_PARTS
            .query(suppliers, |query| query.bind(destination_id).bind(cap.0))?
            .select()
            .await?;
        if rows.first().map(|row| row.try_get("is_cut")).transpose()? == Some(true) {
            return selection(&rows);
        }
        if !outline_parts::build(destination_id).await {
            break;
        }
    }
    BY_OUTLINE
        .run(suppliers, |query| {
            query.bind(destination_id).bind(cap.0).bind(outline_parts::MAX_CORNERS)
        })
        .await
}

/// The hotels around a point.
pub async fn near_point(
    latitude: f64,
    longitude: f64,
    radius_m: f64,
    cap: Cap,
    suppliers: Option<&[String]>,
) -> Result<Selection> {
    const BY_POINT: Select = select!(by_point, "$4");

    BY_POINT
        .run(suppliers, |query| {
            query.bind(point(latitude, longitude)).bind(radius_m).bind(cap.0)
        })
        .await
}

/// The hotels in a map viewport.
pub async fn in_viewport(
    south: f64,
    west: f64,
    north: f64,
    east: f64,
    cap: Cap,
    suppliers: Option<&[String]>,
) -> Result<Selection> {
    const BY_VIEWPORT: Select = select!(by_viewport, "$7");

    let middle = point(f64::midpoint(south, north), f64::midpoint(west, east));
    BY_VIEWPORT
        .run(suppliers, |query| {
            query
                .bind(middle)
                .bind(west)
                .bind(south)
                .bind(east)
                .bind(north)
                .bind(cap.0)
        })
        .await
}

/// The hotels behind ids of ours, of supplier properties or of both, by id. Unknown ids are left out.
pub async fn by_ids<T: AsRef<str>>(ids: &[T], cap: Cap, suppliers: Option<&[String]>) -> Result<Vec<Hotel>> {
    const BY_ID: Select = select!(by_id, "$3");

    BY_ID
        .query(suppliers, |query| query.bind(&TextArray(ids)).bind(cap.0))?
        .select_as()
        .await
}

/// The hotels behind supplier properties, each once, by id.
pub async fn of_properties<T: AsRef<str>>(property_ids: &[T], suppliers: Option<&[String]>) -> Result<Vec<Hotel>> {
    const BY_PROPERTY: Select = select!(by_property, "$2");

    BY_PROPERTY
        .query(suppliers, |query| query.bind(&TextArray(property_ids)))?
        .select_as()
        .await
}

/// Our hotel that this property of a supplier belongs to.
pub async fn of_property(property_id: &str) -> Result<Option<String>> {
    db::query!("SELECT hotel_id FROM own_portal.hotel_members WHERE property_id = {property_id}")
        .scalar()
        .await
}

/// The supplier properties behind hotels. The order is always the same, because the batches a
/// supplier is asked in follow it.
pub async fn members<T: AsRef<str>>(hotel_ids: &[T]) -> Result<Vec<Member>> {
    let hotel_ids = TextArray(hotel_ids);
    db::query!(
        "SELECT m.hotel_id, m.property_id, coalesce(m.property_id = h.primary_property_id, false) AS is_primary,
                coalesce(s.id, 0) AS supplier_id, coalesce(s.organization_id, 0) AS supplier_organization_id,
                coalesce(s.code, '') AS supplier_code,
                upper(coalesce(nullif(trim(p.country_code), ''), nullif(trim(h.country_code), ''), '')) AS country_code
         FROM own_portal.hotel_members m
         JOIN own_portal.hotels h ON h.hotel_id = m.hotel_id
         JOIN own_portal.properties p ON p.property_id = m.property_id
         LEFT JOIN own_portal.suppliers s ON s.id = p.supplier_id
         WHERE m.hotel_id = ANY({hotel_ids}::text[])
         ORDER BY m.hotel_id, m.property_id"
    )
    .select_as()
    .await
}

fn point(latitude: f64, longitude: f64) -> String {
    format!("SRID=4326;POINT({longitude} {latitude})")
}

/// The supplier property a hotel shows when nothing else decides: its primary member, or the first
/// one by id. `None` when no such hotel has a member.
///
/// Read from the members and not from the hotel alone, whose primary property may be gone.
pub async fn presented_property(hotel_id: &str) -> Result<Option<String>> {
    db::query!(
        "SELECT m.property_id
         FROM own_portal.hotel_members m
         JOIN own_portal.hotels h ON h.hotel_id = m.hotel_id
         WHERE m.hotel_id = {hotel_id}
         ORDER BY (m.property_id IS NOT DISTINCT FROM h.primary_property_id) DESC, m.property_id
         LIMIT 1"
    )
    .scalar()
    .await
}

#[cfg(test)]
mod tests {
    use super::Cap;

    #[test]
    fn a_cap_stays_within_its_limits() {
        assert_eq!(
            [-1, 0, 1, 5000, 5001].map(|wanted| Cap::new(wanted).get()),
            [1000, 1000, 1, 5000, 5000]
        );
    }
}
