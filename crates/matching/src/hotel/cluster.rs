//! A canonical hotel as a whole. A pair of hotels is found by one property of each, but merging the two joins everything
//! that they hold, so every other property has a say as well.

use std::collections::BTreeSet;
use std::iter;

use super::candidate::Candidate;
use super::floors::{FAR_M, ONE_DOOR_M};
use super::name::Name;
use super::scorer::{Score, Scorer};
use super::signal::Signal;

/// Below this score two properties do not look like one hotel.
const CONTRADICTS_BELOW: f64 = 0.50;
/// From this score on two properties support the pair they were not asked about.
const SUPPORTS_FROM: f64 = 0.85;

/// A canonical hotel and everything it holds.
#[derive(Clone, Debug, Default)]
pub struct Cluster {
    /// The property that a pair is found by and scored on.
    pub anchor: Candidate,
    pub others: Vec<Candidate>,
}

/// What speaks against two hotels although the properties they were found by agree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Veto {
    Far,
    Country,
    /// The names number two different units.
    Unit,
    Low,
}

/// A property of one hotel beside a property of another.
#[derive(Clone, Debug, PartialEq)]
pub struct MemberPair {
    /// The places of the two among the [members](Cluster::members) of their hotels.
    pub source: usize,
    pub target: usize,
    pub score: f64,
    /// `None` when one of the two has no position.
    pub distance_m: Option<f64>,
    pub veto: Option<Veto>,
}

/// Every property of one hotel beside every property of another. The anchors come first.
#[derive(Clone, Debug, PartialEq)]
pub struct MemberPairs(Vec<MemberPair>);

impl Cluster {
    pub fn hotel_id(&self) -> &str {
        &self.anchor.hotel_id
    }

    /// The anchor is the first one.
    pub fn members(&self) -> impl Iterator<Item = &Candidate> + Clone {
        iter::once(&self.anchor).chain(&self.others)
    }

    pub fn is_alone(&self) -> bool {
        self.others.is_empty()
    }

    /// No hotel may join this one that holds a property of one of them: a hotel never has two properties of a supplier.
    pub fn suppliers(&self) -> BTreeSet<&str> {
        let suppliers = self.members().map(|member| member.supplier.as_str());
        suppliers.filter(|supplier| !supplier.is_empty()).collect()
    }
}

impl Veto {
    /// The stored name.
    pub fn label(self) -> &'static str {
        match self {
            Self::Far => "far",
            Self::Country => "country",
            Self::Unit => "unit",
            Self::Low => "low",
        }
    }

    fn of(source: &Candidate, target: &Candidate, score: &Score) -> Option<Self> {
        let states_country = !source.country_code.is_empty() && !target.country_code.is_empty();
        if score.distance_m.is_some_and(|distance| distance > FAR_M) {
            Some(Self::Far)
        } else if states_country && !source.country_code.eq_ignore_ascii_case(&target.country_code) {
            Some(Self::Country)
        } else if score.fired.contains(&Signal::UnitConflict) {
            Some(Self::Unit)
        } else if score.total < CONTRADICTS_BELOW {
            Some(Self::Low)
        } else {
            None
        }
    }
}

impl MemberPair {
    /// The two that the pair of hotels was found by. They have no say of their own.
    pub fn is_anchor(&self) -> bool {
        (self.source, self.target) == (0, 0)
    }

    pub fn is_support(&self) -> bool {
        !self.is_anchor() && self.score >= SUPPORTS_FROM
    }
}

impl MemberPairs {
    /// `found_by` is the score of the anchors. The others are scored on their own: the question is whether two records
    /// can be one hotel at all, not whether one is the best match of the other.
    pub(super) fn new<'c>(source: &'c Cluster, target: &'c Cluster, found_by: &Score, scorer: &Scorer<'c>) -> Self {
        let mut pairs = vec![MemberPair {
            source: 0,
            target: 0,
            score: found_by.total,
            distance_m: found_by.distance_m,
            veto: None,
        }];
        let targets = || target.members().enumerate();
        let all = source
            .members()
            .enumerate()
            .flat_map(|a| targets().map(move |b| (a, b)));
        for ((source, a), (target, b)) in all.skip(1) {
            // Two properties of one supplier are two hotels to it, however much they look alike.
            if !a.supplier.is_empty() && a.supplier == b.supplier {
                continue;
            }
            let score = scorer.score(a, b);
            pairs.push(MemberPair {
                source,
                target,
                score: score.total,
                distance_m: score.distance_m,
                veto: Veto::of(a, b, &score),
            });
        }
        Self(pairs)
    }

    pub fn iter(&self) -> impl Iterator<Item = &MemberPair> {
        self.0.iter()
    }

    /// Those that the pair of hotels was not found by.
    fn others(&self) -> &[MemberPair] {
        &self.0[1..]
    }

    pub fn others_count(&self) -> usize {
        self.others().len()
    }

    pub fn supports(&self) -> usize {
        self.others().iter().filter(|pair| pair.is_support()).count()
    }

    /// The first contradiction.
    pub fn veto(&self) -> Option<Veto> {
        self.others().iter().find_map(|pair| pair.veto)
    }

    /// The lowest score, 1 when the anchors are alone.
    pub fn lowest(&self) -> f64 {
        self.others().iter().map(|pair| pair.score).fold(1.0, f64::min)
    }
}

/// Whether a supplier lists one hotel twice: the two stand at one door, and have one name or were copied from one record.
///
/// They are no rivals when a hotel looks for its best match, because either is the right one. They are not merged with
/// each other, because a hotel never has two properties of a supplier.
pub(super) fn are_twins(a: &Candidate, b: &Candidate) -> bool {
    if a.supplier.is_empty() || a.supplier != b.supplier || a.hotel_id == b.hotel_id {
        return false;
    }
    let (Some(at), Some(other)) = (a.position, b.position) else {
        return false;
    };
    // Not `<=`: the distance of two opposite points of the earth is not a number, and Go takes it for a short one.
    if at.distance_m(other) > ONE_DOOR_M {
        return false;
    }
    let (name, other) = (Name::new(&a.name), Name::new(&b.name));
    let same_origin = || {
        let mut refs = a.source_refs.iter().filter(|(_, code)| !code.is_empty());
        refs.any(|(supplier, code)| b.source_refs.get(supplier) == Some(code))
    };
    !name.unit_conflict(&other) && (name.same_words(&other) || same_origin())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geo::Point;

    fn hotel(hotel_id: &str, supplier: &str, name: &str, latitude: f64) -> Candidate {
        Candidate {
            hotel_id: hotel_id.into(),
            supplier: supplier.into(),
            name: name.into(),
            country_code: "SA".into(),
            position: Point::new(latitude, 39.8),
            ..Candidate::default()
        }
    }

    fn cluster(members: Vec<Candidate>) -> Cluster {
        let mut members = members.into_iter();
        Cluster {
            anchor: members.next().unwrap(),
            others: members.collect(),
        }
    }

    /// The vetoes of everything beside the anchors.
    fn vetoes(source: &Cluster, target: &Cluster) -> Vec<Option<Veto>> {
        let scorer = Scorer::default();
        let found_by = scorer.score(&source.anchor, &target.anchor);
        let pairs = MemberPairs::new(source, target, &found_by, &scorer);
        assert_eq!(pairs.others_count(), pairs.others().len());
        pairs.others().iter().map(|pair| pair.veto).collect()
    }

    #[test]
    fn every_other_property_has_a_say() {
        let source = cluster(vec![hotel("s", "one", "Palm Hotel", 21.4)]);
        let with = |other: Candidate| cluster(vec![hotel("t", "two", "Palm Hotel", 21.4), other]);
        assert_eq!(vetoes(&source, &with(hotel("t", "three", "Palm Hotel", 21.4))), [None]);
        assert_eq!(
            vetoes(&source, &with(hotel("t", "three", "Palm Hotel", 21.6))),
            [Some(Veto::Far)]
        );
        let abroad = Candidate {
            country_code: "ae".into(),
            ..hotel("t", "three", "Palm Hotel", 21.4)
        };
        assert_eq!(vetoes(&source, &with(abroad)), [Some(Veto::Country)]);
        // A property of the same supplier would keep the two from being merged. It says nothing about the pair.
        assert!(vetoes(&source, &with(hotel("t", "one", "Sea Resort", 21.4))).is_empty());
    }

    #[test]
    fn what_stands_alone_is_contradicted_by_nothing() {
        let (a, b) = (
            hotel("a", "one", "Palm Hotel", 21.4),
            hotel("b", "two", "Palm Hotel", 21.4),
        );
        let (source, target) = (cluster(vec![a]), cluster(vec![b]));
        let scorer = Scorer::default();
        let found_by = scorer.score(&source.anchor, &target.anchor);
        let pairs = MemberPairs::new(&source, &target, &found_by, &scorer);
        assert_eq!((pairs.supports(), pairs.veto(), pairs.lowest()), (0, None, 1.0));
        assert_eq!(pairs.iter().count(), 1);
    }

    #[test]
    fn twins_are_one_hotel_that_a_supplier_lists_twice() {
        let palm = hotel("a", "one", "Palm Hotel", 21.4);
        assert!(are_twins(&palm, &hotel("b", "one", "Hotel Palm", 21.4005)));
        assert!(!are_twins(&palm, &hotel("b", "one", "Hotel Palm", 21.402)));
        assert!(!are_twins(&palm, &hotel("b", "two", "Palm Hotel", 21.4)));
        assert!(!are_twins(&palm, &hotel("a", "one", "Palm Hotel", 21.4)));
        assert!(!are_twins(
            &hotel("a", "one", "Palm 7", 21.4),
            &hotel("b", "one", "Palm 8", 21.4)
        ));

        let copied = |name| Candidate {
            source_refs: [("two".to_owned(), "77".to_owned())].into(),
            ..hotel(name, "one", name, 21.4)
        };
        assert!(are_twins(&copied("Palm Hotel"), &copied("Sea Resort")));
    }
}
