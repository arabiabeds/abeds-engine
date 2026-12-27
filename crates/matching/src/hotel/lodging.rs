//! Which place on an open map one of our properties is.
//!
//! Such a map has no codes of ours. A property is found by its name or its phone number among the places around it, and it
//! counts only when one of them is clearly ahead: next to a hotel stands another one.

use super::name::Name;
use super::phone::Phone;
use super::place::PlaceStatus;

/// How far away a place can be and still be the property, in metres.
pub const LODGING_RADIUS_M: f64 = 300.0;

/// The score that a place needs to be the property for certain. Only an equal phone number or a name that is alike for three
/// quarters come so high: what stands on the very spot under another name is the house next door as often as not.
const CONFIDENT: f64 = 0.70;
/// By how much it has to lead then.
const LEAD: f64 = 0.15;
/// The score from which on a place is worth a look.
const POSSIBLE: f64 = 0.45;
/// How many of these are kept.
const KEPT: usize = 3;

/// A place on the map where a traveller can stay.
#[derive(Clone, Debug)]
pub struct Lodging {
    pub place_id: String,
    /// Everything that it is called, in all languages.
    pub names: Vec<String>,
    pub phones: Vec<String>,
    /// From the property that it may be, in metres.
    pub distance_m: f64,
}

/// A place that a property may be, with the score that says how well the two agree.
#[derive(Clone, Debug, PartialEq)]
pub struct LodgingMatch<'a> {
    pub place_id: &'a str,
    pub distance_m: f64,
    pub score: f64,
}

/// Which of the places a property is. The answer is the one that it is for certain, those that it may be, the best first,
/// or `None`.
///
/// Three fifths of a score are the name, a quarter is the distance, and the rest is an equal phone number. The number also
/// stands for the name: many places are called by their Arabic name only.
pub fn find_lodging<'a>(name: &str, phone: &str, near: &'a [Lodging]) -> Option<(PlaceStatus, Vec<LodgingMatch<'a>>)> {
    let (name, phone) = (Name::new(name), Phone::new(phone));
    let phone = phone.is_plausible().then_some(phone);
    let mut found: Vec<LodgingMatch<'_>> = near
        .iter()
        .filter(|place| place.distance_m <= LODGING_RADIUS_M)
        .map(|place| LodgingMatch {
            place_id: &place.place_id,
            distance_m: place.distance_m,
            score: score(&name, phone.as_ref(), place),
        })
        .collect();
    found.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.place_id.cmp(b.place_id)));
    let best = found.first()?.score;
    let leads = found.get(1).is_none_or(|second| best - second.score >= LEAD);
    let status = if leads && best >= CONFIDENT {
        found.truncate(1);
        PlaceStatus::Confident
    } else {
        found.truncate(KEPT);
        found.retain(|place| place.score >= POSSIBLE);
        PlaceStatus::Ambiguous
    };
    (!found.is_empty()).then_some((status, found))
}

fn score(name: &Name, phone: Option<&Phone>, place: &Lodging) -> f64 {
    let is_near = 0.25 * (1.0 - place.distance_m / LODGING_RADIUS_M);
    if phone.is_some_and(|phone| place.phones.iter().any(|other| phone.matches(&Phone::new(other)))) {
        return 0.60 + is_near + 0.15;
    }
    0.60 * likeness(name, &place.names) + is_near
}

/// How alike a name is to the likest of `others`, from 0 to 1. The same words in another order are the same name, also
/// without the name of the chain behind them, or when they are Arabic ones that somebody has written down differently.
fn likeness(name: &Name, others: &[String]) -> f64 {
    let likeness = |other: &String| {
        let other = Name::new(other);
        if name.same_words(&other)
            || name.same_core(&other)
            || name.same_folded_words(&other)
            || name.same_folded_core(&other)
        {
            return 1.0;
        }
        let squashed = || name.squashed.similarity(&other.squashed);
        let folded = name.folded_similarity(&other).unwrap_or_else(squashed);
        folded.max(name.full.similarity(&other.full))
    };
    others.iter().map(likeness).fold(0.0, f64::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(id: &str, name: &str, phone: &str, distance_m: f64) -> Lodging {
        Lodging {
            place_id: id.into(),
            names: vec![name.into()],
            phones: vec![phone.into()],
            distance_m,
        }
    }

    /// The ids of what is found, and whether it is certain.
    fn found(name: &str, phone: &str, near: &[Lodging]) -> Option<(bool, Vec<String>)> {
        let (status, places) = find_lodging(name, phone, near)?;
        let ids = places.iter().map(|place| place.place_id.to_owned()).collect();
        Some((status == PlaceStatus::Confident, ids))
    }

    fn certain(id: &str) -> Option<(bool, Vec<String>)> {
        Some((true, vec![id.into()]))
    }

    #[test]
    fn a_property_is_the_place_with_its_name() {
        let near = [
            place("a", "Coral Bay Hotel", "", 40.0),
            place("b", "Blue Sea Apartments", "", 5.0),
        ];
        assert_eq!(found("Hotel Coral Bay", "", &near), certain("a"));
        assert_eq!(found("Something Else", "", &near[..1]), None);
        assert_eq!(
            found("Coral Bay Hotel", "", &[place("a", "Coral Bay Hotel", "", 300.5)]),
            None
        );
    }

    #[test]
    fn a_number_stands_for_the_name() {
        let near = [place("a", "فندق خليج المرجان", "+20 65 344 7890", 250.0)];
        assert_eq!(found("Coral Bay Hotel", "0653447890", &near), certain("a"));
        assert_eq!(found("Coral Bay Hotel", "", &near), None);
        assert_eq!(
            found("Coral Bay Hotel", "0000000000", &[place("a", "X", "0000000000", 0.0)]),
            None
        );
    }

    #[test]
    fn two_places_that_agree_alike_are_both_kept() {
        let near = [
            place("b", "Coral Bay Hotel", "", 10.0),
            place("a", "Coral Bay Hotel", "", 10.0),
            place("c", "Coral Bay", "", 60.0),
            place("d", "Coral Bay Villas", "", 90.0),
            place("e", "Blue Sea", "", 0.0),
        ];
        let (is_certain, ids) = found("Coral Bay Hotel", "", &near).unwrap();
        assert!(!is_certain);
        assert_eq!(ids[..2], ["a", "b"]);
        assert!(ids.len() <= KEPT && !ids.contains(&"e".to_owned()));
    }

    #[test]
    fn a_house_on_the_same_spot_with_a_similar_name_only_may_be_the_property() {
        let near = [place("a", "Coral Bay Hotel Apartments", "", 0.0)];
        assert_eq!(found("Coral Bay Hotel", "", &near), Some((false, vec!["a".into()])));
    }
}
