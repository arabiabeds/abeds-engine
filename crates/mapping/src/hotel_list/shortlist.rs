//! Which of our hotels each one in the list can be, the likeliest first.
//!
//! A matching run looks for hotels that belong together, and leaves out those that already do. Here a hotel in the list has
//! to find ours however many suppliers it holds, so the same ways of looking are gone over the hotels of the market:
//!
//! ```text
//! it is on the map:   everything within 2 km, and what has a similar name within 30 km, because one of the two may be on
//!                     the map at the wrong place
//! it is not:          what has a similar name, in its city when the list names one
//! ```
//!
//! The 25 that fit best by name and distance are scored, and the best 6 are kept.

use std::collections::{BTreeMap, HashSet};

use abeds_db::market::MarketHotel;
use abeds_matching::{Candidate, Name, normalize_name};
use serde::{Deserialize, Serialize};

use super::codes::Known;
use super::file::Listed;
use super::market::{Market, position};
use super::places::Described;

const NEAR_M: f64 = 2_000.0;
const SIMILAR_WITHIN_M: f64 = 30_000.0;
/// How alike two names have to be, by their characters.
const SIMILAR: f64 = 0.3;
const SCORED: usize = 25;
const KEPT: usize = 6;

/// By how much the name on the open map has to fit better than the one in the list. What somebody has told us is not given
/// up for something that we have found out unless it helps.
const BY_ANOTHER_NAME: f64 = 0.02;
/// The least score of a hotel whose number is also on the open map.
const WITH_THE_NUMBER: f64 = 0.94;

/// The least score of a hotel that may be the same one as the best.
const TWIN_SCORE: f64 = 0.85;
/// How close it has to be, in metres.
const TWIN_WITHIN_M: f64 = 500.0;

/// The scores that the best hotels are counted by.
const LEVELS: [&str; 4] = ["0.95", "0.90", "0.85", "0.62"];

/// One of our hotels that a hotel in the list can be.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Choice {
    #[serde(flatten)]
    pub hotel: MarketHotel,
    /// `None` when nobody knows where one of the two is.
    pub distance_m: Option<i64>,
    pub score: f64,
    pub name_score: f64,
    /// What speaks for it.
    pub signals: Vec<String>,
    /// The open map has its phone number.
    pub has_number: bool,
}

/// A hotel in the list with those that it can be.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Matched {
    #[serde(flatten)]
    pub listed: Listed,
    /// The name on the open map, when it fits better.
    pub alias: Option<String>,
    /// The hotel that its id leads to.
    pub known: Option<Known>,
    /// The best one first.
    pub choices: Vec<Choice>,
    /// Hotels of ours that may be the same one as the best choice.
    ///
    /// Suppliers have a hotel twice, or a matching run has not brought their two together yet. Whichever is first, the hotel
    /// is found, but another id can be the better one to sell. That is for a person to see, and nothing is done about it
    /// here.
    pub twins: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Tally {
    pub aliases: usize,
    pub numbers: usize,
    /// How many hotels have a choice with at least one of [`LEVELS`].
    pub best: BTreeMap<&'static str, usize>,
}

impl Matched {
    pub fn choice(&self, hotel_id: &str) -> Option<&Choice> {
        self.choices.iter().find(|choice| choice.hotel.hotel_id == hotel_id)
    }
}

pub(super) fn match_hotels(
    listed: Vec<Listed>,
    described: &BTreeMap<String, Described>,
    mut known: BTreeMap<String, Known>,
    market: &Market,
) -> (Vec<Matched>, Tally) {
    let mut tally = Tally::default();
    let matched = listed.into_iter().map(|listed| {
        let known = known.remove(&listed.external_id);
        let described = described.get(&listed.external_id);
        let matched = Matched {
            known,
            ..matched(listed, described, market)
        };
        tally.aliases += usize::from(matched.alias.is_some());
        tally.numbers += matched.choices.iter().filter(|choice| choice.has_number).count();
        for level in LEVELS {
            let is_reached = level.parse().is_ok_and(|level| best(&matched.choices) >= level);
            *tally.best.entry(level).or_default() += usize::from(is_reached);
        }
        matched
    });
    (matched.collect(), tally)
}

fn matched(listed: Listed, described: Option<&Described>, market: &Market) -> Matched {
    let mut choices = choices(&listed.name, &listed, market);
    let mut alias = None;
    if let Some(described) = described {
        if normalize_name(&described.name) != normalize_name(&listed.name) {
            let others = self::choices(&described.name, &listed, market);
            if best(&others) > best(&choices) + BY_ANOTHER_NAME {
                choices = either(choices, others);
                alias = Some(described.name.clone());
            }
        }
        for choice in &mut choices {
            if market.has_number(&choice.hotel, &described.phones) {
                choice.has_number = true;
                choice.score = choice.score.max(WITH_THE_NUMBER);
            }
        }
        sort(&mut choices);
    }
    Matched {
        twins: twins(&choices),
        listed,
        alias,
        known: None,
        choices,
    }
}

fn choices(name: &str, listed: &Listed, market: &Market) -> Vec<Choice> {
    let words = Name::new(name);
    if words.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<(f64, usize)> = match listed.position() {
        Some(here) => {
            let near = market.near(here, SIMILAR_WITHIN_M).filter_map(|(at, distance)| {
                let similarity = market.similarity(&words, at);
                let rank = similarity + (1.0 - distance.min(NEAR_M) / NEAR_M);
                (distance <= NEAR_M || similarity >= SIMILAR).then_some((rank, at))
            });
            near.collect()
        }
        None => {
            let similar = market
                .in_city(&listed.city)
                .map(|at| (market.similarity(&words, at), at));
            similar.filter(|(similarity, _)| *similarity >= SIMILAR).collect()
        }
    };
    let id = |at: usize| &market.hotels[at].hotel_id;
    found.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| id(a.1).cmp(id(b.1))));
    found.truncate(SCORED);
    let found = Vec::from_iter(found.into_iter().map(|(_, at)| at));

    let country = listed.country.trim();
    let source = Candidate {
        hotel_id: "supplier-row".to_owned(),
        supplier: "supplier_file".to_owned(),
        name: name.to_owned(),
        city: listed.city.clone(),
        // A country that is written out cannot be compared with a code.
        country_code: if country.len() == 2 {
            country.to_uppercase()
        } else {
            String::new()
        },
        position: listed.position(),
        ..Candidate::default()
    };
    let scores = market.score(&source, &found);
    let choices = found.iter().zip(scores).map(|(at, score)| Choice {
        hotel: market.hotels[*at].clone(),
        distance_m: score.distance_m.map(|metres| metres.round() as i64),
        score: rounded(score.total),
        name_score: rounded(score.name),
        signals: score.fired.iter().map(|signal| signal.label().to_owned()).collect(),
        has_number: false,
    });
    let mut choices = Vec::from_iter(choices);
    sort(&mut choices);
    choices.truncate(KEPT);
    choices
}

/// Both lists as one, with the higher score of a hotel that is in either.
fn either(mut choices: Vec<Choice>, others: Vec<Choice>) -> Vec<Choice> {
    choices.extend(others);
    sort(&mut choices);
    let mut seen = HashSet::new();
    choices.retain(|choice| seen.insert(choice.hotel.hotel_id.clone()));
    choices.truncate(KEPT);
    choices
}

fn sort(choices: &mut [Choice]) {
    choices.sort_by(|a, b| {
        let by_id = || a.hotel.hotel_id.cmp(&b.hotel.hotel_id);
        b.score.total_cmp(&a.score).then_with(by_id)
    });
}

fn best(choices: &[Choice]) -> f64 {
    choices.first().map_or(0.0, |choice| choice.score)
}

fn twins(choices: &[Choice]) -> Vec<String> {
    let [best, others @ ..] = choices else {
        return Vec::new();
    };
    let is_twin = |other: &&Choice| {
        let positions = position(&best.hotel).zip(position(&other.hotel));
        other.score >= TWIN_SCORE && positions.is_some_and(|(here, there)| here.distance_m(there) <= TWIN_WITHIN_M)
    };
    let twins = others.iter().filter(is_twin);
    twins.map(|twin| twin.hotel.hotel_id.clone()).collect()
}

/// To four decimals.
fn rounded(score: f64) -> f64 {
    (score * 1e4).round() / 1e4
}

#[cfg(test)]
mod tests {
    use super::super::market::tests::market;
    use super::*;

    fn listed(name: &str, position: Option<(f64, f64)>, city: &str) -> Listed {
        let (lat, lon) = position.unzip();
        Listed {
            external_id: "1".to_owned(),
            name: name.to_owned(),
            city: city.to_owned(),
            lat,
            lon,
            ..Listed::default()
        }
    }

    fn found(name: &str, position: Option<(f64, f64)>, city: &str) -> Matched {
        matched(listed(name, position, city), None, &market())
    }

    #[test]
    fn the_hotel_with_the_name_comes_first() {
        let hotel = found("Gullu Konaklari", Some((37.942333, 27.434544)), "");
        let best = &hotel.choices[0];
        assert_eq!((best.hotel.hotel_id.as_str(), best.distance_m), ("H1", Some(71)));
        assert!(best.score >= 0.9);
        // Both have the rare word of the chain. The one that they do not share decides.
        let hotel = found("Crystal Waterworld", Some((36.8605, 31.051)), "");
        assert!(hotel.choices.len() > 1);
        assert_eq!(hotel.choices[0].hotel.hotel_id, "H2");
        assert!(found("...", Some((36.8605, 31.051)), "").choices.is_empty());
    }

    #[test]
    fn a_hotel_without_a_place_is_looked_for_in_its_city() {
        let hotel = found("Semsan Otel", None, "istanbul");
        let ids = Vec::from_iter(hotel.choices.iter().map(|choice| choice.hotel.hotel_id.as_str()));
        assert_eq!(ids, ["H6"]);
        assert_eq!(hotel.choices[0].distance_m, None);
        assert!(hotel.choices[0].score <= 0.94);
        assert!(found("Semsan Otel", None, "Belek").choices.is_empty());
    }

    #[test]
    fn a_hotel_that_we_have_twice_is_named() {
        let hotel = found("Villa Daffodil", Some((36.6001, 29.1001)), "");
        let mut ids = vec![hotel.choices[0].hotel.hotel_id.clone()];
        ids.extend(hotel.twins);
        ids.sort();
        assert_eq!(ids, ["H4", "H5"]);
    }

    #[test]
    fn the_open_map_can_help() {
        let described = |name: &str, phone: &str| Described {
            name: name.to_owned(),
            distance_m: 5,
            name_agreement: 0.6,
            phones: vec![phone.to_owned()],
        };
        let position = Some((37.942333, 27.434544));
        let unknown = listed("Sirince Evi", position, "");
        let alone = matched(unknown.clone(), None, &market());
        let helped = matched(unknown.clone(), Some(&described("Güllü Konakları", "")), &market());
        assert_eq!(helped.alias.as_deref(), Some("Güllü Konakları"));
        assert!(best(&helped.choices) > best(&alone.choices) + BY_ANOTHER_NAME);
        // Another name for the same is no other name.
        let same = matched(
            listed("Gullu Konaklari", position, ""),
            Some(&described("Güllü Konakları", "")),
            &market(),
        );
        assert_eq!(same.alias, None);

        let numbered = matched(unknown, Some(&described("Sirince Evi", "0232 898 31 31")), &market());
        assert!(numbered.choices[0].has_number);
        assert_eq!(numbered.choices[0].score, WITH_THE_NUMBER);
    }
}
