//! Pairs the rooms of a canonical hotel that several suppliers sell.
//!
//! The passes work on canonical rooms, not on supplier rows: a merge is allowed when the two rooms
//! hold no supplier in common, or when the shared supplier lists one room once per board.
//!
//! ```text
//! rows -> candidates   rows that name one canonical room alike become one
//!      -> plan         four passes over each hotel, the surest evidence first:
//!                      exact name, room code, base name, similar name
//!      -> decision     what is merged, what an operator sees and what is only counted
//! ```
//!
//! Each pass sees the rooms as the passes before it joined them. A name that one supplier holds in
//! two rooms is ambiguous: its rooms go to an operator, and no later pass touches them.

mod ambiguity;
mod base_name;
mod candidate;
mod cluster;
mod decision;
mod facets;
mod features;
mod fold;
mod plan;
mod proposal;
mod similar;

pub use ambiguity::{AmbiguousName, AmbiguousRoom, detect_ambiguous_rooms};
pub use candidate::{RoomCandidate, RoomRow, candidates};
pub use decision::{Fate, ProposalRow, RoomDecision, RoomPolicy, RoomTally, Survivors};
pub use fold::{RoomGroup, board_variants, same_names, similar_names};
pub use plan::RejectedPairs;
pub use proposal::{RoomClass, RoomProposal, RoomSignal, propose_exact_rooms, propose_similar_rooms};
