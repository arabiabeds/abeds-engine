//! Two records of one hotel sell largely the same rooms. `room_list` says how well two lists match;
//! this says what the match is worth for the pair.

use super::floors::{FAR_M, SUSPECT_M};
use super::neighbourhood::Rivals;
use super::pair::Pair;

/// How far apart two records may sit for their rooms to settle the pair.
const ROOMS_MATCH_M: f64 = 2000.0;
/// How alike the two names have to be for their rooms to settle the pair. Two hotels of different chains in one street can
/// describe their rooms in the same words: of the pairs that only their rooms would have merged, 11 of 21 were not one
/// hotel where the names were less alike than 0.35, 11 of 55 up to 0.70, and 4 of 206 above.
const ROOMS_MATCH_NAME: f64 = 0.7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RoomsMatch {
    /// Enough for a merge.
    Strong,
    /// The lists match but a guard does not hold: worth a review, never a merge.
    Weak,
}

impl Pair<'_> {
    /// A strong match asks for two records near each other, or a placeholder position within a
    /// city, so a pair without a position is only ever a weak one.
    pub(super) fn rooms_match(&self, rivals: &Rivals) -> Option<RoomsMatch> {
        if self.country_mismatch || self.unit_conflict || self.distance.is_beyond(FAR_M) {
            return None;
        }
        let nearby = self.distance.is_within(ROOMS_MATCH_M) || self.distance.is_suspect_within(SUSPECT_M);
        let guarded = nearby
            && self.same_type
            && self.name >= ROOMS_MATCH_NAME
            && self.both_state_country()
            && !rivals.share_rooms();
        if guarded && self.rooms.is_strong() {
            Some(RoomsMatch::Strong)
        } else {
            self.rooms.is_weak().then_some(RoomsMatch::Weak)
        }
    }
}
