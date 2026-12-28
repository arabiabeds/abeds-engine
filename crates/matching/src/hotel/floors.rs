//! What happens to a blended score: evidence the blend under-reads raises it to a floor, then
//! contradictions cap it.
//!
//! Every threshold was measured against a reference set of known pairs. A label stays with the
//! proposal even when a later cap overturns its floor, because an operator needs the whole story.
//!
//! ```text
//! floors  conclusive 0.93, same name at one door 0.95, same house and strong name 0.95,
//!         same phone 0.95 or 0.94, same name and phone 0.95, photographs 0.95 or 0.90,
//!         same place 0.95 or 0.90, same building 0.95, rooms 0.95 or 0.90,
//!         same name in one town 0.92
//! caps    another unit 0.85, too far 0.60, no trusted position 0.94, two places 0.90,
//!         another country 0.30
//! ```
//!
//! A floor at 0.95 merges a pair for good, so it asks for evidence that is unique to the pair: none
//! of the source's other counterparts may carry it as well.

use super::conclusive::CONFLICT_CEILING;
use super::neighbourhood::Rivals;
use super::pair::{DISTANCE_ZERO_M, Distance, Pair};
use super::place::PlaceSource;
use super::rooms::RoomsMatch;
use super::scorer::NAME_FIRES_AT;
use super::signal::Signal;
use super::vocabulary::Vocabulary;

/// Two records this close are at one door.
pub(super) const ONE_DOOR_M: f64 = 100.0;
/// Beyond this a pair is a chain property across town.
pub(super) const FAR_M: f64 = 5000.0;
/// How far apart two records may be placed when the distance is the field that is wrong: a city.
pub(super) const SUSPECT_M: f64 = 30_000.0;
/// How far apart two records of one name may sit in one town. Wide enough for a supplier that
/// places the hotel at the city centre, narrow enough to keep two branches of a chain apart.
const ONE_TOWN_M: f64 = 3000.0;
/// How far apart two records may sit for a place they share to settle the pair.
const SAME_PLACE_M: f64 = 2000.0;

/// The score at which a pair is merged without an operator.
const SETTLED: f64 = 0.95;
/// Just under it: shown first, decided by an operator.
const ALMOST_SETTLED: f64 = 0.94;
/// A pair a distinctive word settles, and what a pair must score for its building to lift it.
const CONCLUSIVE: f64 = 0.93;
const SAME_NAME_NEARBY: f64 = 0.92;
/// Worth a review and never a merge on its own. Two places by Google hold a pair here too.
const WEAK_EVIDENCE: f64 = 0.90;
/// Neighbouring units of one building are the wrong pairs a floor for equal names would promote.
const UNIT_CONFLICT_CAP: f64 = 0.85;
const FAR_CAP: f64 = 0.60;

/// The character similarity of two names that counts as strong beside an equal house number.
///
/// Not the name score of the blend, which is far more generous on such pairs: "Sirkeci Konak Hotel"
/// and "Sirkeci Konak Hotel Spa Resort All Inclusive Istanbul" are 0.33 alike here and 0.89 there.
const STRONG_NAME: f64 = 0.80;
/// The one a shared phone needs to settle a pair. Below it a manager's line on two units is common,
/// so a genuine rebrand waits for an operator there.
const PHONE_NAME: f64 = 0.40;
/// How many shared photographs settle a pair.
const IMAGES_MIN: usize = 2;

/// A score being worked out.
pub(super) struct Verdict {
    pub total: f64,
    pub fired: Vec<Signal>,
}

impl Verdict {
    /// The signal fires even when the score was above the floor already.
    fn raise(&mut self, floor: f64, signal: Signal) {
        self.total = self.total.max(floor);
        self.fired.push(signal);
    }

    fn cap(&mut self, cap: f64) {
        self.total = self.total.min(cap);
    }

    /// For a signal that several steps can find.
    fn fire_once(&mut self, signal: Signal) {
        if !self.fired.contains(&signal) {
            self.fired.push(signal);
        }
    }

    /// The order is fixed: the floors, then the caps, so that no floor undoes a cap.
    pub(super) fn settle(&mut self, pair: &Pair, rivals: &Rivals, vocabulary: Option<&Vocabulary>) {
        let distance_is_wrong = self.apply_floors(pair, rivals, vocabulary);
        self.apply_caps(pair, distance_is_wrong);
        self.total = self.total.clamp(0.0, 1.0);
    }

    /// Whether evidence holds that is stronger than the distance, which then caps nothing.
    ///
    /// The floors only ever raise, but their order still matters: it is the order the signals are
    /// stored in, and [`same_building`](Self::same_building) reads what the floors before it left.
    /// Rooms and the name in one town come after it and cannot make a building count.
    fn apply_floors(&mut self, pair: &Pair, rivals: &Rivals, vocabulary: Option<&Vocabulary>) -> bool {
        // The floors at 0.95 merge a pair, so they answer to its contradictions: "Zabeel House
        // Hotel" and "Zabeel House Apartments" share a door and are two properties.
        let guarded = pair.distance.trusted().is_some() && pair.same_type && pair.conflict < CONFLICT_CEILING;

        if let (Some(vocabulary), Some(distance)) = (vocabulary, pair.distance.trusted())
            && vocabulary.settles(pair, distance, rivals)
        {
            self.raise(CONCLUSIVE, Signal::Conclusive);
        }
        self.same_name_at_one_door(pair, rivals, guarded);
        if guarded
            && pair.distance.is_within(ONE_DOOR_M)
            && pair.characters >= STRONG_NAME
            && pair.address == Some(1.0)
            && !rivals.carry_house(pair.b)
        {
            self.raise(SETTLED, Signal::AddressCorroborated);
        }
        self.same_phone(pair, rivals);
        let named_and_called_alike = same_name_and_phone(pair, rivals);
        if named_and_called_alike {
            self.raise(SETTLED, Signal::IdenticalNamePhone);
        }
        let images = countable_images(pair, rivals);
        match images {
            0 => {}
            1 => self.raise(WEAK_EVIDENCE, Signal::ImageMatchWeak),
            _ => self.raise(SETTLED, Signal::ImageMatch),
        }
        let place = place_identifies(pair, rivals);
        match place {
            None => {}
            Some(false) => self.raise(WEAK_EVIDENCE, Signal::PlaceSameWeak),
            Some(true) => self.raise(SETTLED, Signal::PlaceSame),
        }
        self.same_building(pair, rivals, guarded);
        let rooms = pair.rooms_match(rivals);
        match rooms {
            None => {}
            Some(RoomsMatch::Weak) => self.raise(WEAK_EVIDENCE, Signal::RoomsMatchWeak),
            Some(RoomsMatch::Strong) => self.raise(SETTLED, Signal::RoomsMatch),
        }
        self.same_name_in_one_town(pair);

        named_and_called_alike || images >= IMAGES_MIN || place == Some(true) || rooms == Some(RoomsMatch::Strong)
    }

    /// One name at one door, unless a neighbour carries it too. A trailing chain name or another
    /// transliteration does not make it another name; the rare-word guard then has nothing to say,
    /// because the words that differ are the ones read past.
    ///
    /// Three readings of the name, the strictest first, and the first that holds is reported.
    fn same_name_at_one_door(&mut self, pair: &Pair, rivals: &Rivals, guarded: bool) {
        if !pair.distance.is_within(ONE_DOOR_M) {
            return;
        }
        let (a, b) = (&pair.a.name, &pair.b.name);
        let unique = !rivals.carry_name(pair.b);
        if unique && guarded && a.same_words(b) {
            self.raise(SETTLED, Signal::IdenticalNameClose);
        } else if unique && pair.same_type && a.same_core(b) {
            self.raise(SETTLED, Signal::IdenticalNameClose);
            self.fired.push(Signal::BrandSuffix);
        } else if pair.same_type && a.same_folded_core(b) && !rivals.carry_folded_name(pair.b) {
            self.raise(SETTLED, Signal::IdenticalNameClose);
            self.fire_once(Signal::TranslitName);
        }
    }

    /// One building, one number, whatever the names say: a rebrand keeps its switchboard. A number
    /// a neighbour carries too is a property manager's.
    ///
    /// Rare words that contradict do not count here: a rebrand is such a contradiction. The radius
    /// is the one the neighbours are seen in, so that no shared number within it goes unnoticed.
    fn same_phone(&mut self, pair: &Pair, rivals: &Rivals) {
        let one_building = pair.distance.is_within(DISTANCE_ZERO_M) && pair.phones_agree() && pair.same_type;
        if one_building && !rivals.carry_phone(&pair.a.phone) {
            let floor = if pair.characters >= PHONE_NAME {
                SETTLED
            } else {
                ALMOST_SETTLED
            };
            self.raise(floor, Signal::PhoneCorroborated);
        }
    }

    /// A footprint often holds several hotels, so it only lifts what other evidence already holds
    /// at the top of the review band. "Swissotel Makkah" and "Swissotel Al Maqam" are two hotels in
    /// one tower.
    ///
    /// The shared footprint is reported either way, so that its worth can be measured.
    fn same_building(&mut self, pair: &Pair, rivals: &Rivals, guarded: bool) {
        let Some(shared) = pair.building.as_ref().filter(|_| pair.distance.trusted().is_some()) else {
            return;
        };
        self.fired.push(Signal::SameBuilding);
        let identifies = !shared.complex && !pair.unit_conflict && !rivals.lie_in(shared.building);
        if guarded && self.total >= CONCLUSIVE && identifies {
            self.raise(SETTLED, Signal::SameBuildingName);
        }
    }

    /// One name in one town is worth a review whatever else disagrees. The floor has no label of
    /// its own and no guards: the caps come after it.
    fn same_name_in_one_town(&mut self, pair: &Pair) {
        if !pair.distance.is_within(ONE_TOWN_M) {
            return;
        }
        let (a, b) = (&pair.a.name, &pair.b.name);
        if a.same_words(b) {
            self.total = self.total.max(SAME_NAME_NEARBY);
        } else if a.same_folded_words(b) {
            self.total = self.total.max(SAME_NAME_NEARBY);
            self.fire_once(Signal::TranslitName);
        }
    }

    /// `distance_is_wrong` lifts the two caps that rest on the positions, because the floors that
    /// set it exist for pairs whose positions are wrong. Their signals still fire, and the unit,
    /// the place and the country cap such a pair like any other.
    fn apply_caps(&mut self, pair: &Pair, distance_is_wrong: bool) {
        if pair.unit_conflict {
            self.cap(UNIT_CONFLICT_CAP);
            self.fired.push(Signal::UnitConflict);
        }
        if pair.distance.is_beyond(FAR_M) && !distance_is_wrong {
            self.cap(FAR_CAP);
        }
        // Without a distance nothing tells two branches of one chain apart.
        let missing = match pair.distance {
            Distance::Trusted(_) => None,
            Distance::Suspect(_) => Some(Signal::SuspectCoordinates),
            Distance::Unlocated => Some(Signal::NoCoordinates),
        };
        if let Some(signal) = missing {
            if !distance_is_wrong {
                self.cap(ALMOST_SETTLED);
            }
            self.fired.push(signal);
        }
        if pair.place_conflict {
            self.cap(WEAK_EVIDENCE);
            self.fired.push(Signal::PlaceConflict);
        }
        if pair.country_mismatch {
            self.total = (self.total * 0.3).min(0.3);
        }
    }
}

/// The same name and the same number, which no neighbour carries. Two suppliers geocode such a
/// hotel kilometres apart; distance is then the field that is wrong.
///
/// A pair without a trusted distance qualifies too.
fn same_name_and_phone(pair: &Pair, rivals: &Rivals) -> bool {
    let (a, b) = (&pair.a.name, &pair.b.name);
    pair.phones_agree()
        && pair.same_type
        && !pair.country_mismatch
        && !pair.distance.is_beyond(SUSPECT_M)
        && (a.same_words(b) || a.same_core(b) || a.same_folded_core(b))
        && !pair.unit_conflict
        && !rivals.carry_phone(&pair.a.phone)
}

/// How many shared photographs count. No name is asked for, because a rebrand keeps its photos;
/// what tells sibling units apart is the unit number, the type and a rival with the same photo.
fn countable_images(pair: &Pair, rivals: &Rivals) -> usize {
    let placed = match pair.distance {
        Distance::Trusted(distance) => distance <= FAR_M,
        Distance::Suspect(distance) => distance <= SUSPECT_M,
        Distance::Unlocated => pair.both_state_country(),
    };
    if pair.shared_images == 0 || pair.country_mismatch || pair.unit_conflict || !placed || rivals.share_images() {
        return 0;
    }
    // A hotel and the apartments beside it share photos, and managers of holiday homes reuse them
    // across their units. One photograph is the review band.
    let doubtful = !pair.same_type || pair.is_untyped() && pair.characters < NAME_FIRES_AT;
    if doubtful { 1 } else { pair.shared_images }
}

/// Whether the place both resolve to settles the pair; `None` when there is none. A place that does
/// not settle it is still worth a review.
fn place_identifies(pair: &Pair, rivals: &Rivals) -> Option<bool> {
    let source = pair.same_place.filter(|_| !pair.country_mismatch)?;
    let nearby = pair.distance.is_within(SAME_PLACE_M) || pair.distance.is_suspect_within(SUSPECT_M);
    let guarded = nearby && pair.same_type && !pair.unit_conflict && pair.both_state_country();
    Some(source == PlaceSource::Google && guarded && !rivals.share_place())
}
