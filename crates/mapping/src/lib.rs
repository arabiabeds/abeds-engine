//! Which hotels, rooms and destinations of our suppliers are one and the same, as our own people decide it.
//!
//! ```text
//! matching run ──> queue ──> decision ──> one hotel, room or destination of ours with the members of both
//!                uploaded list ──^            └──> detachment   a member that does not belong there gets its own hotel
//! ```
//!
//! - `hotels`, `rooms` and `destinations` show the queue; `rooms` also fills its own.
//! - `decisions`, `imports` and `detachments` change what belongs together.
//! - `hotel_run`, `room_run` and `destination_run` find the pairs, and merge those that are beyond doubt.
//! - `evidence` finds out beforehand what else tells that two hotels are one.
//! - `hotel_list` finds the hotels of a supplier that we do not sell yet among ours. It changes nothing.
//! - `legs` tells which suppliers a run holds against each other: all of them.
//! - `runs` lists the long jobs, such as these, and `unswept` the suppliers that still wait for one.
//!
//! How alike two hotels or two rooms are is worked out in the `matching` crate. Our hotels are the same ones for every
//! organization, so nothing here asks for one.

mod automatic;
mod csv;
mod decisions;
mod destination_run;
mod destinations;
mod detachments;
mod evidence;
mod hotel_list;
mod hotel_run;
mod hotels;
mod imports;
mod legs;
mod room_run;
mod rooms;
mod runs;
mod unswept;

use abeds_db::{Error, Result};
use abeds_foundation::error::ApiError;
use serde::ser::{Error as _, SerializeMap};
use serde::{Serialize, Serializer};

pub use abeds_matching::room::RoomClass;
pub use abeds_matching::{EvidenceClass, HotelPolicy};
pub use automatic::{Merges, Purpose};
pub use decisions::{BulkAcceptance, Decision, accept, accept_all, reject};
pub use destination_run::{DestinationRun, DestinationSweep, DestinationTally};
pub use destinations::{DestinationProposal, DestinationQueue, destination_queue};
pub use detachments::{Detachment, detach};
pub use evidence::{
    BuildingTally, Google, Imported, PhotoTally, PlaceTally, Properties, Survey, find_buildings, find_places,
    hash_photos, import_buildings, import_places,
};
pub use hotel_list::{HotelList, Note, Settings as HotelListSettings, Stage};
pub use hotel_run::{Annotated, Annotation, HotelRun, Queue, Reread, Swept, Tally};
pub use hotels::{Facets, HotelProposal, HotelQueue, Selection, hotel_queue};
pub use imports::{Commit, Rollback, Upload, commit, roll_back, template, upload};
pub use legs::{Leg, Legs};
pub use room_run::{Folded, Folds, RoomRun, RoomRunTally, RoomStep, RoomSweep};
pub use rooms::{FoundRooms, RoomProposal, RoomQueue, propose_rooms, room_queue};
pub use runs::{Rerun, Run, Runs, newest_runs};
pub use unswept::{Complete, Unswept};

fn refused(error: ApiError) -> Error {
    Error::new(error.code.status(), error)
}

fn invalid(field: &str, message: impl Into<String>) -> Error {
    refused(ApiError::invalid(message).with_field(field))
}

fn no_such(what: &str) -> Error {
    refused(ApiError::not_found(format!("no such {what}")))
}

/// What `text` names among the values there are. An empty text names none.
fn one_of<T: Copy>(field: &str, text: &str, all: &[T], name: fn(T) -> &'static str) -> Result<Option<T>> {
    let named = all.iter().copied().find(|value| name(*value) == text);
    if named.is_none() && !text.is_empty() {
        let names: Vec<&str> = all.iter().copied().map(name).collect();
        let message = format!("{field} must be one of: {}", names.join(", "));
        return Err(invalid(field, message));
    }
    Ok(named)
}

/// Writes the fields of two sides beside each other: the `name` of each becomes `name_a` and `name_b`.
fn beside_each_other<T: Serialize, S: Serializer>(sides: &[T; 2], serializer: S) -> Result<S::Ok, S::Error> {
    let mut fields = serializer.serialize_map(None)?;
    for (side, letter) in sides.iter().zip(['a', 'b']) {
        let side = serde_json::to_value(side).map_err(S::Error::custom)?;
        for (name, value) in side.as_object().into_iter().flatten() {
            fields.serialize_entry(&format!("{name}_{letter}"), value)?;
        }
    }
    fields.end()
}

fn is_false(flag: &bool) -> bool {
    !flag
}
