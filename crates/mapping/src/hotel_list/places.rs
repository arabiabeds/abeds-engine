//! What the open map knows about a hotel in the list.
//!
//! Our side of a comparison has an address, a phone number and stars. A supplier often sends a name and a position. The open
//! map makes the thin side thicker, and its licences let us keep what it says, which those of Google and others do not. Two
//! things of it are used:
//!
//! - a second name. "Zinciriye Kadim Otel" is the "Kadim Otel" there, and also with us;
//! - the phone number. When it is the one that we have, two sources that know nothing of each other name one line. Another
//!   number means nothing, because a hotel has several.
//!
//! The places are those that `evidence:import-places` has read.

use std::collections::BTreeMap;

use abeds_db::open_places::Somewhere;
use abeds_matching::geo::Point;
use abeds_matching::{Name, Phone};
use serde::{Deserialize, Serialize};

use super::file::Listed;
use super::grid::Grid;
use super::market::Market;

/// How far a place may be from the hotel, in metres. Somebody else has put it on the map, and its name decides.
const AROUND_M: f64 = 1_500.0;
/// How well its name has to agree.
const AGREEMENT: f64 = 0.55;

/// Up to here a place is where the hotel is.
const NEAR_M: f64 = 300.0;
/// From here on it is somewhere else.
const FAR_M: f64 = 20_000.0;

/// The place that a hotel in the list is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Described {
    /// The one of its names that agrees best.
    pub name: String,
    pub distance_m: i64,
    pub name_agreement: f64,
    pub phones: Vec<String>,
}

/// The best place of each hotel, by its id in the list. Two thirds of what makes a place the best one are its name.
pub(super) fn describe(listed: &[Listed], places: &[Somewhere], market: &Market) -> BTreeMap<String, Described> {
    let grid = Grid::new(places.iter().map(|place| Point::new(place.latitude, place.longitude)));
    let mut described = BTreeMap::new();
    for hotel in listed {
        let Some(here) = hotel.position() else {
            continue;
        };
        let name = Name::new(&hotel.name);
        let found = grid.near(here, AROUND_M).filter_map(|(at, distance)| {
            let names = std::iter::once(&places[at].name).chain(&places[at].other_names);
            let names = names.map(|other| (market.agreement_of(&name, &Name::new(other)), other));
            let (agreement, other) = names.reduce(|best, next| if next.0 > best.0 { next } else { best })?;
            let score = 0.65 * agreement + 0.35 * nearness(distance);
            (agreement >= AGREEMENT).then_some((score, at, distance, agreement, other))
        });
        // Of two equally good ones the first is taken, so that the next run takes it as well.
        let best = found.max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
        if let Some((_, at, distance, agreement, other)) = best {
            let described_as = Described {
                name: other.clone(),
                distance_m: distance.round() as i64,
                name_agreement: (agreement * 1e3).round() / 1e3,
                phones: plausible(&places[at].phones),
            };
            described.insert(hotel.external_id.clone(), described_as);
        }
    }
    described
}

/// 1 where a place is, 0 where it is no longer one, and in between by how many times as far.
fn nearness(metres: f64) -> f64 {
    let times = metres.clamp(NEAR_M, FAR_M) / NEAR_M;
    1.0 - times.log10() / (FAR_M / NEAR_M).log10()
}

fn plausible(phones: &[String]) -> Vec<String> {
    let phones = phones.iter().filter(|phone| Phone::new(phone).is_plausible());
    phones.cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::super::market::tests::market;
    use super::*;

    fn place(names: [&str; 2], latitude: f64, phone: &str) -> Somewhere {
        Somewhere {
            name: names[0].to_owned(),
            other_names: vec![names[1].to_owned()],
            phones: vec!["0000000".to_owned(), phone.to_owned()],
            latitude,
            longitude: 27.4338,
        }
    }

    #[test]
    fn a_hotel_is_the_place_around_it_with_its_name() {
        let hotel = Listed {
            external_id: "1".to_owned(),
            name: "Gullu Konaklari Sirince".to_owned(),
            lat: Some(37.942333),
            lon: Some(27.434544),
            ..Listed::default()
        };
        let nowhere = Listed {
            lat: None,
            external_id: "2".to_owned(),
            ..hotel.clone()
        };
        let places = [
            place(["Şirince Pansiyon", "x"], 37.9423, "+90 232 111 22 33"),
            place(["بيوت", "Güllü Konaklari"], 37.9424, "+90 232 898 3131"),
            place(["Güllü Konaklari", ""], 37.9594, "+90 232 898 3132"),
        ];
        let described = describe(&[hotel, nowhere], &places, &market());
        assert_eq!(Vec::from_iter(described.keys()), ["1"]);
        let place = &described["1"];
        assert_eq!((place.name.as_str(), place.distance_m), ("Güllü Konaklari", 66));
        assert_eq!(place.phones, ["+90 232 898 3131"]);
    }

    #[test]
    fn nearness_fades_between_300_m_and_20_km() {
        assert_eq!([0.0, 300.0, 20_000.0, 1e6].map(nearness), [1.0, 1.0, 0.0, 0.0]);
        assert!((nearness(3_000.0) - 0.4517).abs() < 1e-4);
    }
}
