//! Whether two supplier properties are one hotel.
//!
//! [`Scorer`] gives a pair a score from 0 to 1 and names the evidence behind it. A pair at 0.95 can
//! be merged without an operator and a merge cannot be undone, so whatever lifts a pair that high
//! carries guards. One pair goes through these steps:
//!
//! ```text
//! Candidate      one property as its supplier states it
//!   -> Prepared  its fields in comparable form, and the evidence the page holds about it
//!   -> Pair      every raw signal of two of them
//!   -> join      a code that names the other record settles the pair at 1
//!   -> blend     otherwise the weighted mean of the signals both sides have the data for
//!   -> floors    evidence the blend under-reads raises the score, contradictions then cap it
//! ```
//!
//! - `name`, `fold`, `brand`, `property_type`, `rarity` and `vocabulary` read names; `address`,
//!   `phone`, `city`, `country`, `images`, `place`, `building` and `rooms` read the rest.
//! - `join`, `conclusive`, `rooms` and `floors` decide, `scorer` runs the steps.
//! - `neighbourhood` holds the source's other counterparts: evidence one of them carries too says
//!   nothing about this pair.
//!
//! What is decided is not a pair of properties but one of canonical hotels, a [`Cluster`] each:
//!
//! ```text
//! Shortlist         a hotel and everything the lookup says it could be
//!   -> Ranking      the best first, and how clearly it leads
//!   -> MemberPairs  what the other members of the two hotels say about each other
//!   -> HotelProposal  -- look_back: the same seen from the other hotel -->  HotelPolicy: merge, or ask
//! ```
//!
//! `evidence` names a pair by the strongest thing that speaks for it. `lodging` prepares some of it: it finds the place on an
//! open map that a property is.
//!
//! Something a supplier does not state is no evidence in either direction. It is kept apart from a
//! disagreement everywhere, mostly as `None` against 0 or `false`.

mod address;
mod brand;
mod building;
mod candidate;
mod city;
mod cluster;
mod conclusive;
mod country;
mod evidence;
mod floors;
mod fold;
mod images;
mod join;
mod lodging;
mod name;
mod neighbourhood;
mod pair;
mod phone;
mod place;
mod policy;
mod prepared;
mod property_type;
mod proposal;
mod ranking;
mod rarity;
mod rooms;
mod scorer;
mod signal;
mod vocabulary;

pub use building::Building;
pub use candidate::Candidate;
pub use city::{CityPairs, CitySpellings};
pub use cluster::{Cluster, MemberPair, MemberPairs, Veto};
pub use evidence::EvidenceClass;
pub use lodging::{LODGING_RADIUS_M, Lodging, LodgingMatch, find_lodging};
pub use name::Name;
pub use phone::Phone;
pub use place::{PlaceRef, PlaceSource, PlaceStatus};
pub use policy::{Hold, HotelPolicy};
pub use proposal::{HotelProposal, MUTUAL_BEST, Shortlist};
pub use ranking::{Ranking, RunnerUp, Standing};
pub use scorer::{Catalogue, PageEvidence, Score, Scorer, Weights};
pub use signal::Signal;
pub use vocabulary::Vocabulary;
