//! A property's room list, read as evidence about the building it is in.
//!
//! Two records of one hotel sell largely the same rooms, but so do two hotels that both sell
//! "Standard" and "Deluxe". A match therefore also needs a room that not every hotel has: a named
//! tower, a rare view or a rare word.
//!
//! `parse` reads each room name into facets with the vocabulary of `words`; `compare` holds two
//! lists against each other. What the result is worth for a pair of hotels is decided in `hotel`.

mod compare;
mod parse;
mod words;

pub(crate) use compare::RoomEvidence;
pub use parse::{ListedRoom, RoomKey, parse_rooms};
