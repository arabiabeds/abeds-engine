//! The scorer: what it is told, the steps a pair goes through and the weighted blend.

use std::collections::{HashMap, HashSet};

use super::building::Building;
use super::candidate::Candidate;
use super::city::CityPairs;
use super::floors::Verdict;
use super::neighbourhood::Neighbourhood;
use super::pair::{Pair, distance_score};
use super::place::PlaceRef;
use super::prepared::Prepared;
use super::signal::Signal;
use super::vocabulary::Vocabulary;
use crate::geo::CoordKey;
use crate::room_list::RoomKey;
use crate::text::eq_ignore_case;

/// The name score a reader can act on. It does not gate what the name contributes, which is
/// continuous.
pub(super) const NAME_FIRES_AT: f64 = 0.35;

/// Scores how likely two supplier properties are one hotel.
///
/// A score is the same number, to the last bit, on every machine and in the Go service: the
/// thresholds were calibrated on it, and one bit can carry a pair over 0.95.
#[derive(Clone, Copy, Debug, Default)]
pub struct Scorer<'a> {
    pub weights: Weights,
    /// Without one, names are compared by characters only and no pair is conclusive.
    pub vocabulary: Option<&'a Vocabulary>,
    pub catalogue: Option<&'a Catalogue>,
    pub evidence: Option<&'a PageEvidence>,
}

/// How much each signal counts in the blend. 0 switches it off.
///
/// The weights need not add up to 1: the blend divides by those that counted. The floors do not
/// read them, so a phone still settles a pair when its weight is 0.
#[derive(Clone, Copy, Debug)]
pub struct Weights {
    /// Switches the join by code on, and by source reference with it. A join settles the pair, so
    /// how far the weight is above 0 means nothing.
    pub external_code: f64,
    /// Switches the join by Giata code on.
    pub giata: f64,
    pub name: f64,
    pub distance: f64,
    pub address: f64,
    pub city: f64,
    pub country: f64,
    pub postal_code: f64,
    pub star: f64,
    /// Light, because the pairs a phone decides are rebrands, and a floor decides those.
    pub phone: f64,
}

impl Default for Weights {
    fn default() -> Self {
        Self {
            external_code: 1.0,
            giata: 1.0,
            name: 0.40,
            distance: 0.30,
            address: 0.15,
            city: 0.05,
            country: 0.05,
            postal_code: 0.05,
            star: 0.05,
            phone: 0.10,
        }
    }
}

/// What the whole catalogue says, read once per run. All of it takes evidence away except
/// `city_pairs`, so an empty catalogue is the more trusting one.
#[derive(Clone, Debug, Default)]
pub struct Catalogue {
    /// The [keys](super::Phone::key) of the numbers many properties carry: switchboards, which say
    /// nothing about a pair.
    ///
    /// Go counts a number as one when a single supplier has it on two properties, or the catalogue
    /// on more than four. One hotel seen by four suppliers keeps its number that way.
    pub shared_phones: HashSet<String>,
    /// The positions a supplier stamps on properties it could not locate. In Go that is three
    /// properties of one supplier on one key; two can be a building with two listings.
    pub suspect_coords: HashSet<CoordKey>,
    pub city_pairs: CityPairs,
    /// The image hashes many properties carry: logos, stock photos.
    pub generic_images: HashSet<u64>,
}

/// Evidence about the properties of one page, by property id. A missing entry is no evidence.
#[derive(Clone, Debug, Default)]
pub struct PageEvidence {
    /// Perceptual hashes (dHash) of the property's photographs.
    pub images: HashMap<String, Vec<u64>>,
    pub places: HashMap<String, Vec<PlaceRef>>,
    pub buildings: HashMap<String, Building>,
    /// Room lists as [`parse_rooms`](crate::room_list::parse_rooms) reads them.
    pub rooms: HashMap<String, Vec<RoomKey>>,
}

/// How likely a pair is one hotel, and why.
#[derive(Clone, Debug, PartialEq)]
pub struct Score {
    /// 0 to 1.
    pub total: f64,
    /// The evidence found, in the order it was read.
    pub fired: Vec<Signal>,
    /// `None` when a side has no position. A distance from a placeholder position is reported too,
    /// although the score did not use it.
    pub distance_m: Option<f64>,
    /// The name signal before its weight.
    pub name: f64,
    /// `None` when a side states no house number, 0 when they state different ones.
    pub address: Option<f64>,
}

impl<'a> Scorer<'a> {
    /// Scores a pair on its own, as if no other candidate carried the same evidence. That can only
    /// be too high: what makes a word or a number worthless shows in the rest of the shortlist.
    pub fn score(&self, a: &'a Candidate, b: &'a Candidate) -> Score {
        let (a, b) = (Prepared::new(self, a), Prepared::new(self, b));
        self.score_prepared(&a, &b, &Neighbourhood::default())
    }

    /// Scores a source against each of its counterparts with the others in view: evidence a
    /// neighbour carries too settles nothing.
    pub fn score_all(&self, source: &'a Candidate, counterparts: &[&'a Candidate]) -> Vec<Score> {
        let source = Prepared::new(self, source);
        let counterparts: Vec<Prepared> = counterparts
            .iter()
            .map(|candidate| Prepared::new(self, candidate))
            .collect();
        let neighbourhood = Neighbourhood::new(&source, &counterparts);
        let score = |target| self.score_prepared(&source, target, &neighbourhood);
        counterparts.iter().map(score).collect()
    }

    /// A join, or else the blend with its floors and caps. A join never reaches the caps, which is
    /// why it checks for contradictions itself.
    fn score_prepared(&self, source: &Prepared, target: &Prepared, neighbourhood: &Neighbourhood) -> Score {
        let pair = Pair::read(source, target, self.vocabulary);
        let verdict = match pair.join(self.weights.external_code > 0.0, self.weights.giata > 0.0) {
            Some(join) => Verdict {
                total: 1.0,
                fired: vec![join],
            },
            None => {
                let mut verdict = self.blend(&pair);
                let rivals = neighbourhood.rivals_of(&target.candidate.hotel_id);
                verdict.settle(&pair, &rivals, self.vocabulary);
                verdict
            }
        };
        Score {
            total: verdict.total,
            fired: verdict.fired,
            distance_m: pair.distance.stated(),
            name: pair.name,
            address: pair.address,
        }
    }

    /// The weighted mean of the signals both sides have the data for. The order is part of the
    /// result: it is the order the sum is taken in.
    fn blend(&self, pair: &Pair) -> Verdict {
        let (a, b) = (pair.a.candidate, pair.b.candidate);
        let weights = &self.weights;
        let mut blend = Blend::default();

        blend.add(
            weights.name,
            Some(pair.name),
            (pair.name >= NAME_FIRES_AT).then_some(Signal::Name),
        );
        if weights.name > 0.0 && pair.name >= NAME_FIRES_AT && pair.transliterated {
            blend.fired.push(Signal::TranslitName);
        }
        let distance = pair.distance.trusted().map(distance_score);
        blend.add_positive(weights.distance, distance, Signal::Distance);
        blend.add_positive(weights.address, pair.address, Signal::Address);
        let same_city = pair.a.city == pair.b.city || self.learned_city(&pair.a.city, &pair.b.city);
        blend.add_match(
            weights.city,
            !a.city.is_empty() && !b.city.is_empty(),
            same_city,
            Signal::City,
        );
        // Another country suppresses the pair later; it does not dilute the blend.
        blend.add_match(weights.country, pair.same_country(), true, Signal::Country);
        let same_postal_code = eq_ignore_case(a.postal_code.trim(), b.postal_code.trim());
        let both_stated = !a.postal_code.is_empty() && !b.postal_code.is_empty();
        blend.add_match(weights.postal_code, both_stated, same_postal_code, Signal::PostalCode);
        // Half a star apart is one rating.
        let both_rated = a.star_rating > 0.0 && b.star_rating > 0.0;
        let same_star = (a.star_rating - b.star_rating).abs() <= 0.5;
        blend.add_match(weights.star, both_rated, same_star, Signal::Star);
        // Another number only dilutes the blend: one in eight pairs known to be one hotel has two.
        blend.add_match(weights.phone, pair.phone.is_some(), pair.phones_agree(), Signal::Phone);

        blend.finish()
    }

    /// Both names are normalised already.
    fn learned_city(&self, a: &str, b: &str) -> bool {
        self.catalogue
            .is_some_and(|catalogue| catalogue.city_pairs.contains(a, b))
    }
}

/// A weighted mean being summed up.
#[derive(Default)]
struct Blend {
    sum: f64,
    weight: f64,
    fired: Vec<Signal>,
}

impl Blend {
    /// `score` is `None` when a side lacks the data: nothing is added, not even the weight, so a
    /// hotel is not marked down for a field its supplier does not have.
    fn add(&mut self, weight: f64, score: Option<f64>, fires: Option<Signal>) {
        let Some(score) = score.filter(|_| weight > 0.0) else {
            return;
        };
        self.sum += weight * score;
        self.weight += weight;
        self.fired.extend(fires);
    }

    /// Fires for any agreement at all. A score of 0 still counts its weight.
    fn add_positive(&mut self, weight: f64, score: Option<f64>, signal: Signal) {
        let positive = score.is_some_and(|score| score > 0.0);
        self.add(weight, score, positive.then_some(signal));
    }

    fn add_match(&mut self, weight: f64, comparable: bool, matches: bool, signal: Signal) {
        self.add_positive(weight, comparable.then_some(f64::from(matches)), signal);
    }

    fn finish(self) -> Verdict {
        let total = if self.weight > 0.0 { self.sum / self.weight } else { 0.0 };
        Verdict {
            total,
            fired: self.fired,
        }
    }
}
