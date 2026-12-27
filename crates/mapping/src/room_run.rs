//! The job that finds the rooms which are one and the same, and makes one room of ours of them where nothing speaks against
//! it.
//!
//! ```text
//! folds    inside every hotel of one supplier: the rooms that the supplier lists several times
//! sweep    inside every hotel of ours that several suppliers sell: which of their rooms are the same
//! ```
//!
//! The folds come first, because in the sweep a name that one supplier holds in two rooms does not say which of the two
//! another supplier means. They are decided by what the supplier itself says, so they leave nothing for an operator. The
//! sweep merges what is beyond doubt and puts the rest into the queue.
//!
//! A merge never reaches out of its hotel, so several hotels can be worked on at once.

mod folds;
mod report;
mod sweep;

use abeds_db::Result;
use abeds_db::room_candidates::Candidate;
use abeds_matching::room::{RoomClass, RoomRow, RoomTally};
use serde::Serialize;

use crate::automatic::{Merges, Purpose};

/// How many hotels are read at a time.
const PAGE: i64 = 1_000;

/// A run, as it was asked for.
#[derive(Clone, Debug)]
pub struct RoomRun {
    pub folds: Folds,
    /// The score from which on the rooms of two suppliers are merged. `None` merges nothing, and folds nothing either.
    pub merge_from: Option<f64>,
    /// The kinds of pairs that an operator decides about, whatever they score.
    pub hold: Vec<RoomClass>,
    /// How many hotels the sweep looks at. `None` for all.
    pub limit: Option<i64>,
    /// How many hotels are merged at once.
    pub workers: usize,
}

/// The suppliers that list a room several times, by the way in which they do it.
#[derive(Clone, Debug, Default)]
pub struct Folds {
    /// Once for every rate plan, with the plan in the code of the room.
    pub by_rate_code: Vec<String>,
    /// With nothing at all that tells the rooms apart.
    pub identical: Vec<String>,
    /// By one name, or nearly so.
    pub by_name: Vec<String>,
    /// The score from which on two names are nearly one.
    pub similar_from: f64,
    /// Once for every board, with the board at the end of the name.
    pub by_board: Vec<String>,
    /// How many hotels of its suppliers each fold looks at. `None` for all.
    pub limit: Option<i64>,
}

/// What a run has done so far.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct RoomRunTally {
    pub by_rate_code: Folded,
    pub identical: Folded,
    pub by_name: Folded,
    pub by_board: Folded,
    pub sweep: RoomSweep,
}

/// What the step has done so far that a run is at.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(untagged)]
pub enum RoomStep<'a> {
    Fold(&'a Folded),
    Sweep(&'a RoomSweep),
}

/// Hears after every page how far a run has come. A step is called as it is in the [`RoomRunTally`].
pub type Progress<'a> = &'a (dyn Fn(&'static str, RoomStep<'_>) + Sync);

/// What a fold has done.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Folded {
    /// The hotels of its suppliers that it has looked at.
    pub hotels: usize,
    /// The groups of rooms that are one.
    pub groups: usize,
    /// The pairs of rooms with nearly one name.
    pub pairs: usize,
    /// What became of both.
    #[serde(flatten)]
    pub merges: Merges,
    /// The rooms that went.
    pub absorbed: usize,
}

/// What the sweep has done.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct RoomSweep {
    pub hotels: usize,
    /// The pairs that it has found, by what found them.
    pub exact_name: usize,
    pub room_code: usize,
    pub base_name: usize,
    pub similar_name: usize,
    /// What became of those that needed no operator.
    #[serde(flatten)]
    pub merges: Merges,
    /// Pairs for an operator.
    pub asked: usize,
    /// Names that a supplier holds in several rooms.
    pub ambiguous: usize,
    /// Pairs that a merge has settled or made impossible.
    pub superseded: u64,
}

impl RoomRun {
    pub async fn run(&self, mut purpose: Purpose<'_>, progress: Progress<'_>) -> Result<RoomRunTally> {
        let mut tally = RoomRunTally::default();
        if self.merge_from.is_some() {
            self.fold(&mut purpose, &mut tally, progress).await?;
        }
        self.sweep(&mut purpose, &mut tally, progress).await?;
        Ok(tally)
    }
}

impl RoomSweep {
    fn count(&mut self, found: &RoomTally) {
        self.exact_name += found.exact_name;
        self.room_code += found.room_code;
        self.base_name += found.base_name;
        self.similar_name += found.similar_name;
        self.ambiguous += found.ambiguous;
    }
}

pub(crate) fn row(room: Candidate) -> RoomRow {
    RoomRow {
        canonical_hotel_id: room.canonical_hotel_id,
        canonical_room_id: room.canonical_room_id,
        source_room_id: room.source_room_id,
        supplier_code: room.supplier_code,
        supplier_property_code: room.supplier_property_code,
        name: room.name,
        room_code: room.room_code,
    }
}
