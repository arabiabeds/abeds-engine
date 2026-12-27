//! What an operator may draw: a GeoJSON polygon, or several.
//!
//! PostGIS repairs a broken polygon instead of refusing it. A ring of one position becomes an area, and coordinates that
//! are texts become a place in the Atlantic. So everything is checked here first.

use serde::Deserialize;
use serde_json::{Value, json};

/// A triangle has three corners and comes back to the first.
const FEWEST_POSITIONS: usize = 4;

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Geometry {
    r#type: String,
    coordinates: Value,
}

/// Longitude and latitude, and maybe a height.
type Position = Vec<f64>;
/// The outer ring, and then the holes.
type Polygon = Vec<Vec<Position>>;

/// The geometry as a GeoJSON `MultiPolygon` without heights, or what is wrong with it.
pub fn multi_polygon(geometry: &Geometry) -> Result<String, String> {
    if geometry.coordinates.is_null() {
        return Err("geometry has no coordinates".to_owned());
    }
    let polygons = match &*geometry.r#type {
        "MultiPolygon" => {
            let polygons = Vec::<Polygon>::deserialize(&geometry.coordinates);
            let polygons = polygons.map_err(|error| format!("decode multipolygon coordinates: {error}"))?;
            if polygons.is_empty() {
                return Err("multipolygon has no polygons".to_owned());
            }
            for (at, polygon) in polygons.iter().enumerate() {
                check(polygon).map_err(|reason| format!("polygon {at}: {reason}"))?;
            }
            polygons
        }
        "Polygon" => {
            let polygon = Polygon::deserialize(&geometry.coordinates);
            let polygon = polygon.map_err(|error| format!("decode polygon coordinates: {error}"))?;
            check(&polygon)?;
            vec![polygon]
        }
        "" => return Err("geometry has no type".to_owned()),
        other => return Err(format!("unsupported geometry type {other:?}")),
    };
    // A column of the map takes no heights.
    let flat = |ring: &Vec<Position>| {
        ring.iter()
            .map(|position| [position[0], position[1]])
            .collect::<Vec<_>>()
    };
    let coordinates: Vec<Vec<Vec<[f64; 2]>>> = polygons
        .iter()
        .map(|polygon| polygon.iter().map(flat).collect())
        .collect();
    Ok(json!({"type": "MultiPolygon", "coordinates": coordinates}).to_string())
}

fn check(polygon: &Polygon) -> Result<(), String> {
    if polygon.is_empty() {
        return Err("polygon has no rings".to_owned());
    }
    for (at, ring) in polygon.iter().enumerate() {
        if ring.len() < FEWEST_POSITIONS {
            return Err(format!("ring {at} has {} positions, need at least 4", ring.len()));
        }
        for (place, position) in ring.iter().enumerate() {
            let [longitude, latitude, ..] = position[..] else {
                let count = position.len();
                return Err(format!(
                    "ring {at} position {place} has {count} coordinates, need longitude and latitude"
                ));
            };
            if longitude.abs() > 180.0 || latitude.abs() > 90.0 {
                return Err(format!(
                    "ring {at} position {place} ({longitude},{latitude}) is off the globe"
                ));
            }
        }
        // It is not closed for them: whoever sends an open ring has lost a part of it.
        if ring[0][..2] != ring[ring.len() - 1][..2] {
            return Err(format!("ring {at} is not closed"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outline(geometry: Value) -> Result<Value, String> {
        let geometry = Geometry::deserialize(geometry).unwrap();
        multi_polygon(&geometry).map(|outline| serde_json::from_str(&outline).unwrap())
    }

    #[test]
    fn a_polygon_is_one_of_several_and_has_no_heights() {
        let drawn = json!([[[39.8, 21.4, 277.0], [39.9, 21.4], [39.9, 21.5], [39.8, 21.4, 12.5]]]);
        let flat = json!([[[[39.8, 21.4], [39.9, 21.4], [39.9, 21.5], [39.8, 21.4]]]]);
        let wanted = json!({"type": "MultiPolygon", "coordinates": flat});
        assert_eq!(
            outline(json!({"type": "Polygon", "coordinates": drawn})).as_ref(),
            Ok(&wanted)
        );
        let drawn = json!({"type": "MultiPolygon", "coordinates": [drawn], "crs": {"type": "name"}});
        assert_eq!(outline(drawn), Ok(wanted));
    }

    #[test]
    fn what_postgis_would_repair_is_refused() {
        let ring = json!([[0, 0], [1, 0], [1, 1], [0, 0]]);
        let cases = [
            (json!([]), "polygon has no rings"),
            (json!([[[0, 0]]]), "ring 0 has 1 positions, need at least 4"),
            (json!([ring, [[0, 0], [1, 0], [1, 1], [0, 1]]]), "ring 1 is not closed"),
            (
                json!([[[0, 0], [1], [1, 1], [0, 0]]]),
                "ring 0 position 1 has 1 coordinates, need longitude and latitude",
            ),
            (
                json!([[[0, 0], [1, 90.5], [1, 1], [0, 0]]]),
                "ring 0 position 1 (1,90.5) is off the globe",
            ),
        ];
        for (coordinates, reason) in cases {
            let drawn = outline(json!({"type": "Polygon", "coordinates": coordinates}));
            assert_eq!(drawn, Err(reason.to_owned()));
        }
        assert!(outline(json!({"type": "Polygon", "coordinates": [[["0", "0"]]]})).is_err());
        assert!(outline(json!({"type": "Point", "coordinates": [0, 0]})).is_err());
    }
}
