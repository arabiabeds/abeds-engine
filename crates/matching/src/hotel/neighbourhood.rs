//! The other counterparts of a source. Evidence they carry too says nothing about one pair.
//!
//! A phone number on three counterparts is a property manager's, a name on three is a complex, and
//! a set of photographs on two is one block whose apartments are listed separately. The guards of
//! the floors ask those questions here.

use super::building::Building;
use super::images;
use super::pair::DISTANCE_ZERO_M;
use super::phone::Phone;
use super::place::same_place;
use super::prepared::Prepared;
use crate::room_list::RoomEvidence;

/// The counterparts of one source that can contest a pair.
#[derive(Debug, Default)]
pub(super) struct Neighbourhood<'p> {
    /// Those within reach of the source. One without a position is among them: it may be next door.
    /// Empty when the source has none, because everything read here needs a located pair.
    near: Vec<&'p Prepared<'p>>,
    /// Those anywhere that share a photograph, a place or a distinctive room list with the source.
    /// Not only the near ones: this evidence also serves records without a position or on a wrong
    /// one, so a rival may seem to be far away.
    images: Vec<&'p str>,
    places: Vec<&'p str>,
    rooms: Vec<&'p str>,
}

impl<'p> Neighbourhood<'p> {
    pub(super) fn new(source: &Prepared, counterparts: &'p [Prepared<'p>]) -> Self {
        let mut all = Self::default();
        for other in counterparts {
            let id = other.candidate.hotel_id.as_str();
            if id == source.candidate.hotel_id {
                continue;
            }
            if images::shared(&source.images, &other.images) > 0 {
                all.images.push(id);
            }
            if same_place(source.places, other.places).is_some() {
                all.places.push(id);
            }
            if RoomEvidence::of(source.rooms, other.rooms).is_strong() {
                all.rooms.push(id);
            }
            if is_near(source, other) {
                all.near.push(other);
            }
        }
        all
    }

    /// Everyone but the pair's own counterpart.
    pub(super) fn rivals_of<'n>(&'n self, hotel_id: &'n str) -> Rivals<'n> {
        Rivals { all: self, hotel_id }
    }
}

/// An unknown position counts as near: read as far away, it would switch the guards off wherever
/// data is missing.
fn is_near(source: &Prepared, other: &Prepared) -> bool {
    match (source.candidate.position, other.candidate.position) {
        (None, _) => false,
        (_, None) => true,
        (Some(a), Some(b)) => a.distance_m(b) <= DISTANCE_ZERO_M,
    }
}

/// The neighbourhood as one pair sees it: without the pair's own counterpart.
pub(super) struct Rivals<'n> {
    all: &'n Neighbourhood<'n>,
    hotel_id: &'n str,
}

impl Rivals<'_> {
    fn any(&self, test: impl Fn(&Prepared) -> bool) -> bool {
        self.all
            .near
            .iter()
            .any(|other| other.candidate.hotel_id != self.hotel_id && test(other))
    }

    fn anywhere(&self, ids: &[&str]) -> bool {
        ids.iter().any(|id| *id != self.hotel_id)
    }

    /// A word a neighbour carries too names the district, a landmark or the complex.
    pub(super) fn carry_any(&self, words: &[&String]) -> bool {
        self.any(|other| words.iter().any(|word| other.name.words.contains(word)))
    }

    /// Compares the names without their chain, also for a floor that rests on the whole name: a
    /// neighbour under another operator's label contests as well.
    pub(super) fn carry_name(&self, counterpart: &Prepared) -> bool {
        self.any(|other| other.name.same_core(&counterpart.name))
    }

    /// The question for a floor granted on the folded names: a neighbour that folds to the same
    /// name contests, although its plain name differs.
    pub(super) fn carry_folded_name(&self, counterpart: &Prepared) -> bool {
        self.any(|other| other.name.shares_folded_core(&counterpart.name))
    }

    /// A door that several counterparts state is an office block. A neighbour without a house
    /// number does not contest.
    pub(super) fn carry_house(&self, counterpart: &Prepared) -> bool {
        let house = &counterpart.address.house;
        house.is_some() && self.any(|other| other.address.house == *house)
    }

    pub(super) fn carry_phone(&self, phone: &Phone) -> bool {
        self.any(|other| other.phone.matches(phone))
    }

    /// Compares the id of the footprint only, not its source, as Go does.
    pub(super) fn lie_in(&self, building: &Building) -> bool {
        self.any(|other| other.building.is_some_and(|b| b.id == building.id))
    }

    pub(super) fn share_images(&self) -> bool {
        self.anywhere(&self.all.images)
    }

    pub(super) fn share_place(&self) -> bool {
        self.anywhere(&self.all.places)
    }

    pub(super) fn share_rooms(&self) -> bool {
        self.anywhere(&self.all.rooms)
    }
}
