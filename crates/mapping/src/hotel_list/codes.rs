//! Whether the company already knows an id of the list.
//!
//! The catalogue of the whole company holds the codes of many suppliers. When an id of the list is one of them, we have the
//! hotel for nothing. It is also the most dangerous step, because the numbers of all suppliers look alike. Of the 5,862 ids
//! of one supplier 5,728 were there, on average 5,272 km from where the hotel is. So an id counts only when all of this is
//! so, and no setting changes that:
//!
//! - it leads to one of our hotels, by its code at Expedia or at Juniper;
//! - that place is close to the hotel in the list. A hotel that nobody can put on the map has no id that counts;
//! - it is from a numbering that the settings name. `expedia`, `expedia_rapid` and `expedia_site` are three of them, and the
//!   codes of our own hotels are those of `expedia_rapid`.
//!
//! This service does not read that catalogue. `scripts/hotel-list/export-code-hits.sh` looks the ids up, and we read its
//! file.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{BufReader, ErrorKind};
use std::path::Path;

use abeds_db::Result;
use abeds_db::market::MarketHotel;
use abeds_matching::geo::Point;
use serde::{Deserialize, Serialize};

use super::file::Listed;
use super::market::Market;
use super::settings::Settings;
use crate::csv::{Row, Table};

/// What the company knows under an id.
pub(super) struct Hit {
    namespace: String,
    central_hotel_id: String,
    name: String,
    position: Option<Point>,
    expedia: String,
    juniper: String,
}

/// A hotel of ours that an id leads to for certain.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Known {
    pub hotel: MarketHotel,
    pub namespace: String,
    pub central_hotel_id: String,
    pub central_name: String,
    /// From the hotel in the list to where the company has it.
    pub distance_m: i64,
}

/// How the ids of the list fare in one numbering. A numbering with many hits thousands of kilometres away has nothing to do
/// with the supplier, and whoever reads the workbook should see that.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Namespace {
    pub namespace: String,
    pub hits: usize,
    /// We have the hotel.
    pub ours: usize,
    /// Both sides have a position.
    pub comparable: usize,
    pub mean_deviation_m: Option<i64>,
    pub within_radius: usize,
    pub accepted: usize,
}

/// The hits by the id that they belong to. A file that is not there has none.
pub(super) fn read(file: &Path) -> Result<HashMap<String, Vec<Hit>>> {
    let mut hits: HashMap<String, Vec<Hit>> = HashMap::new();
    let file = match File::open(file) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(hits),
        file => file?,
    };
    let needed = ["code", "namespace", "lat", "lng", "eps_code", "jp_code"];
    let mut table = Table::open(BufReader::new(file), &needed)?;
    while let Some(row) = table.next()? {
        hits.entry(row.get("code").to_owned()).or_default().push(hit(&row));
    }
    Ok(hits)
}

fn hit(row: &Row<'_>) -> Hit {
    let degrees = |column: &str| row.get(column).parse().ok();
    let position = degrees("lat").zip(degrees("lng"));
    Hit {
        namespace: row.get("namespace").to_owned(),
        central_hotel_id: row.get("hotel_id").to_owned(),
        name: row.get("hotel_name").to_owned(),
        position: position.and_then(|(latitude, longitude)| Point::new(latitude, longitude)),
        expedia: row.get("eps_code").to_owned(),
        juniper: row.get("jp_code").to_owned(),
    }
}

/// The hotels that are known for certain, by the id in the list, and what became of the hits in each numbering, the one with
/// the most hits first.
pub(super) fn verify(
    listed: &[Listed],
    hits: &HashMap<String, Vec<Hit>>,
    market: &Market,
    settings: &Settings,
) -> (BTreeMap<String, Known>, Vec<Namespace>) {
    let mut known: BTreeMap<String, Known> = BTreeMap::new();
    // With the sum of the distances.
    let mut namespaces: BTreeMap<&str, (Namespace, f64)> = BTreeMap::new();
    for hotel in listed {
        let mut nearest: Option<Known> = None;
        for hit in hits.get(&hotel.external_id).into_iter().flatten() {
            let (counts, metres) = namespaces.entry(&hit.namespace).or_default();
            let ours = ours(hit, market);
            counts.hits += 1;
            counts.ours += usize::from(ours.is_some());
            let Some((here, there)) = hotel.position().zip(hit.position) else {
                continue;
            };
            let distance = here.distance_m(there);
            counts.comparable += 1;
            *metres += distance;
            if distance > f64::from(settings.code_verify_radius_m) {
                continue;
            }
            counts.within_radius += 1;
            let distance_m = distance.round() as i64;
            let is_nearer = nearest.as_ref().is_none_or(|known| distance_m < known.distance_m);
            if let Some(ours) = ours.filter(|_| is_nearer && settings.code_namespaces.contains(&hit.namespace)) {
                nearest = Some(Known {
                    hotel: ours.clone(),
                    namespace: hit.namespace.clone(),
                    central_hotel_id: hit.central_hotel_id.clone(),
                    central_name: hit.name.clone(),
                    distance_m,
                });
            }
        }
        if let Some(nearest) = nearest {
            if let Some((counts, _)) = namespaces.get_mut(nearest.namespace.as_str()) {
                counts.accepted += 1;
            }
            known.insert(hotel.external_id.clone(), nearest);
        }
    }
    let mut namespaces = Vec::from_iter(namespaces.into_iter().map(|(namespace, (counts, metres))| Namespace {
        namespace: namespace.to_owned(),
        mean_deviation_m: (counts.comparable > 0).then(|| (metres / counts.comparable as f64).round() as i64),
        ..counts
    }));
    namespaces.sort_by_key(|counts| Reverse(counts.hits));
    (known, namespaces)
}

fn ours<'a>(hit: &Hit, market: &'a Market) -> Option<&'a MarketHotel> {
    let juniper = || market.member("juniper", &hit.juniper);
    market.member("expedia", &hit.expedia).or_else(juniper)
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use super::super::market::tests::market;
    use super::*;

    #[test]
    fn an_id_counts_only_where_the_hotel_is() {
        let settings = r#"{"supplier": "x", "input": {"path": "x.csv", "columns": {"name": 0}}, "countries": ["TR"],
                           "code_namespaces": ["expedia_rapid"]}"#;
        let listed = |id: &str, position: Option<(f64, f64)>| Listed {
            external_id: id.to_owned(),
            lat: position.map(|(latitude, _)| latitude),
            lon: position.map(|(_, longitude)| longitude),
            ..Listed::default()
        };
        let here = Some((37.942333, 27.434544));
        let hit = |namespace: &str, position: (f64, f64), expedia: &str| Hit {
            namespace: namespace.to_owned(),
            central_hotel_id: "C1".to_owned(),
            name: "Gullu".to_owned(),
            position: Point::new(position.0, position.1),
            expedia: expedia.to_owned(),
            juniper: String::new(),
        };
        let near = (37.9424, 27.4337);
        let hits = HashMap::from([
            (
                "162015".to_owned(),
                vec![
                    hit("nuitee", (-33.86, 151.2), "7725333"),
                    hit("expedia_rapid", near, "10962533"),
                ],
            ),
            (
                "999".to_owned(),
                vec![hit("expedia", near, "10962533"), hit("expedia_rapid", near, "555")],
            ),
            ("777".to_owned(), vec![hit("expedia_rapid", near, "10962533")]),
        ]);
        let listed = [listed("162015", here), listed("999", here), listed("777", None)];
        let settings = Settings::from_str(settings).unwrap();
        let (known, namespaces) = verify(&listed, &hits, &market(), &settings);
        assert_eq!(Vec::from_iter(known.keys()), ["162015"]);
        assert_eq!(
            (&*known["162015"].hotel.hotel_id, known["162015"].distance_m),
            ("H1", 74)
        );

        let counts = Vec::from_iter(namespaces.iter().map(|counts| {
            let Namespace {
                namespace,
                hits,
                ours,
                comparable,
                within_radius,
                accepted,
                ..
            } = counts;
            (
                namespace.as_str(),
                [*hits, *ours, *comparable, *within_radius, *accepted],
            )
        }));
        let expected = [
            ("expedia_rapid", [3, 2, 2, 2, 1]),
            ("expedia", [1, 1, 1, 1, 0]),
            ("nuitee", [1, 1, 1, 0, 0]),
        ];
        assert_eq!(counts, expected);
        assert!(namespaces[2].mean_deviation_m.unwrap() > 10_000_000);
    }
}
