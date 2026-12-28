//! The raw signals of two properties. All of them are read before anything is decided, so a score
//! reports what the records say even when a join or a cap decides the pair.

use super::building::Building;
use super::place::{PlaceSource, conflicting, same_place};
use super::prepared::Prepared;
use super::property_type::PropertyType;
use super::vocabulary::Vocabulary;
use super::{country::Country, images};
use crate::room_list::RoomEvidence;

/// At or below this distance two records are at one door for the blend.
const DISTANCE_FULL_M: f64 = 100.0;
/// At or beyond it distance says nothing for the pair, and a neighbour no longer contests it.
pub(super) const DISTANCE_ZERO_M: f64 = 2000.0;

/// Every raw signal of a pair, read before anything is decided.
pub(super) struct Pair<'p> {
    pub a: &'p Prepared<'p>,
    pub b: &'p Prepared<'p>,
    pub distance: Distance,
    /// Also true when a name states no type.
    pub same_type: bool,
    /// The character similarity of the two names, the scale the floors were measured on.
    pub characters: f64,
    /// The name signal of the blend: the rarity-weighted one when there is a vocabulary.
    pub name: f64,
    /// Rare words that contradict; 0 without a vocabulary.
    pub conflict: f64,
    /// Transliteration folding decided the name signal.
    pub transliterated: bool,
    pub address: Option<f64>,
    /// Whether the numbers agree; `None` when they are no evidence: missing, a placeholder or a
    /// switchboard.
    pub phone: Option<bool>,
    pub shared_images: usize,
    pub same_place: Option<PlaceSource>,
    pub place_conflict: bool,
    /// The footprint both lie in.
    pub building: Option<SharedBuilding<'p>>,
    pub rooms: RoomEvidence,
    /// Both sides state a country, and not the same one.
    pub country_mismatch: bool,
    pub unit_conflict: bool,
}

pub(super) struct SharedBuilding<'p> {
    pub building: &'p Building,
    /// Either side's assignment says so.
    pub complex: bool,
}

/// How far apart two records are, and whether that can be believed.
#[derive(Clone, Copy, Debug)]
pub(super) enum Distance {
    /// At least one side has no position.
    Unlocated,
    /// At least one side sits on a placeholder position.
    Suspect(f64),
    Trusted(f64),
}

impl Distance {
    fn of(a: &Prepared, b: &Prepared) -> Self {
        let (Some(at_a), Some(at_b)) = (a.candidate.position, b.candidate.position) else {
            return Self::Unlocated;
        };
        let distance = at_a.distance_m(at_b);
        if a.suspect || b.suspect {
            Self::Suspect(distance)
        } else {
            Self::Trusted(distance)
        }
    }

    /// The distance where it can be believed.
    pub(super) fn trusted(self) -> Option<f64> {
        match self {
            Self::Trusted(distance) => Some(distance),
            _ => None,
        }
    }

    /// The distance between the positions as stated, for a report. No rule may rest on it.
    pub(super) fn stated(self) -> Option<f64> {
        match self {
            Self::Trusted(distance) | Self::Suspect(distance) => Some(distance),
            Self::Unlocated => None,
        }
    }

    pub(super) fn is_within(self, metres: f64) -> bool {
        self.trusted().is_some_and(|distance| distance <= metres)
    }

    /// Not the opposite of [`is_within`](Self::is_within): without a trusted distance both are
    /// false.
    pub(super) fn is_beyond(self, metres: f64) -> bool {
        self.trusted().is_some_and(|distance| distance > metres)
    }

    /// Whether a placeholder position is involved and the records are still this close.
    pub(super) fn is_suspect_within(self, metres: f64) -> bool {
        matches!(self, Self::Suspect(distance) if distance <= metres)
    }
}

/// 1 at one door, falling to 0 where distance stops being evidence.
pub(super) fn distance_score(metres: f64) -> f64 {
    if metres <= DISTANCE_FULL_M {
        1.0
    } else if metres >= DISTANCE_ZERO_M {
        0.0
    } else {
        1.0 - ((metres - DISTANCE_FULL_M) / (DISTANCE_ZERO_M - DISTANCE_FULL_M))
    }
}

impl<'p> Pair<'p> {
    pub(super) fn read(a: &'p Prepared<'p>, b: &'p Prepared<'p>, vocabulary: Option<&Vocabulary>) -> Self {
        let characters = a.name.full.similarity(&b.name.full);
        let name = match vocabulary {
            Some(vocabulary) => NameSignal::weighted(a, b, vocabulary),
            None => NameSignal {
                score: characters,
                conflict: 0.0,
                transliterated: false,
            },
        };
        let building = match (a.building, b.building) {
            (Some(a), Some(b)) if a.same(b) => Some(SharedBuilding {
                building: a,
                complex: a.complex || b.complex,
            }),
            _ => None,
        };
        Self {
            a,
            b,
            distance: Distance::of(a, b),
            same_type: types_agree(a, b),
            characters,
            name: name.score,
            conflict: name.conflict,
            transliterated: name.transliterated,
            address: a.address.agreement(&b.address),
            phone: (a.phone_usable && b.phone_usable).then(|| a.phone.matches(&b.phone)),
            shared_images: images::shared(&a.images, &b.images),
            same_place: same_place(a.places, b.places),
            place_conflict: conflicting(a.places, b.places),
            building,
            rooms: RoomEvidence::of(a.rooms, b.rooms),
            country_mismatch: matches!((&a.country, &b.country), (Some(a), Some(b)) if a != b),
            unit_conflict: a.name.unit_conflict(&b.name),
        }
    }

    pub(super) fn phones_agree(&self) -> bool {
        self.phone == Some(true)
    }

    /// Both sides state a country, and the same one.
    pub(super) fn same_country(&self) -> bool {
        self.a.country.is_some() && self.a.country == self.b.country
    }

    pub(super) fn both_state_country(&self) -> bool {
        self.a.country.is_some() && self.b.country.is_some()
    }

    /// Neither name says what kind of property it is: typically a holiday home.
    pub(super) fn is_untyped(&self) -> bool {
        self.a.name.property_type.is_none() && self.b.name.property_type.is_none()
    }
}

/// What two names say. The fields are those of [`Pair`].
struct NameSignal {
    score: f64,
    conflict: f64,
    transliterated: bool,
}

impl NameSignal {
    /// The words weighed by rarity, or the characters where they say more. The folded spelling is
    /// one more reading of the characters: it can raise the score and never lowers it.
    fn weighted(a: &Prepared, b: &Prepared, vocabulary: &Vocabulary) -> Self {
        let rarity = &vocabulary.rarity;
        let (a, b) = (&a.name, &b.name);
        let conflict = rarity.conflict(&a.words, &b.words);
        let squashed = a.squashed.similarity(&b.squashed);
        let folded = a.folded_similarity(b).unwrap_or(squashed);
        let score = rarity.similarity(&a.words, &b.words, conflict, squashed.max(folded));
        Self {
            score,
            conflict,
            transliterated: folded > squashed && score == folded,
        }
    }
}

/// Whether the property types agree. A name that states none agrees with any.
///
/// "Hotel" and "apartment" agree when both records are in a country that files them as one kind.
/// Elsewhere they stay two: in Dubai the hotel and the hotel apartments of one brand stand side by
/// side.
fn types_agree(a: &Prepared, b: &Prepared) -> bool {
    let (Some(type_a), Some(type_b)) = (a.name.property_type, b.name.property_type) else {
        return true;
    };
    let furnished_units = |country: &Option<Country>| country.as_ref().is_some_and(Country::files_apartments_as_hotels);
    type_a == type_b
        || matches!(
            (type_a, type_b),
            (PropertyType::Hotel, PropertyType::Apartment) | (PropertyType::Apartment, PropertyType::Hotel)
        ) && furnished_units(&a.country)
            && furnished_units(&b.country)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_fades_between_100_m_and_2_km() {
        assert_eq!(distance_score(100.0), 1.0);
        assert_eq!(distance_score(1050.0), 0.5);
        assert_eq!(distance_score(2000.0), 0.0);
    }

    #[test]
    fn a_suspect_distance_is_stated_but_not_trusted() {
        let suspect = Distance::Suspect(50.0);
        assert_eq!((suspect.stated(), suspect.trusted()), (Some(50.0), None));
        assert!(suspect.is_suspect_within(100.0) && !suspect.is_within(100.0) && !suspect.is_beyond(10.0));
    }
}
