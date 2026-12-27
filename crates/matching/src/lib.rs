//! Finds which supplier properties are the same hotel and which of their rooms are the same room.
//!
//! [`Scorer`] says how likely two properties are one hotel; [`room`] pairs the rooms of a hotel
//! several suppliers sell. Everything here is a pure function: the caller reads the candidates,
//! writes the proposals and runs the merges.
//!
//! Scores and proposals equal the Go service's bit for bit, which `parity/goldens/matching` holds
//! them to. One bit can carry a pair over the score at which it merges without an operator, so two
//! rules hold for every line that touches a score:
//!
//! - the order of a sum is part of the result, and no sum runs over a hash map;
//! - nothing uses `mul_add` or the math functions of the standard library; `math` says why.

pub mod geo;
mod hotel;
mod math;
pub mod room;
pub mod room_list;
mod text;
mod trigram;

pub use hotel::*;
pub use text::normalize_name;
