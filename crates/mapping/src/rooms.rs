//! The queue of the pairs of rooms, and what an operator does to fill it for a hotel.

use std::collections::HashMap;

use abeds_db::canonical_merges::Entity;
use abeds_db::mapping_proposals::{self, Found, Proposal};
use abeds_db::room_proposals::{self, Room};
use abeds_db::{Result, room_candidates};
use abeds_foundation::json;
use abeds_matching::room::{RoomDecision, RoomPolicy, RoomRow, RoomSignal, Survivors, candidates};
use jiff::Timestamp;
use serde::Serialize;

use crate::room_run::row;
use crate::{beside_each_other, invalid};

#[derive(Debug, Serialize)]
pub struct RoomQueue {
    /// How many pairs have the status.
    pub total: u64,
    pub returned: usize,
    pub proposals: Vec<RoomProposal>,
}

#[derive(Debug, Serialize)]
pub struct RoomProposal {
    id: i64,
    entity_type: String,
    id_a: String,
    id_b: String,
    score: f64,
    signals: Vec<String>,
    status: String,
    #[serde(serialize_with = "json::whole_seconds")]
    created_at: Timestamp,
    canonical_hotel_id: String,
    hotel_name: String,
    /// The same two rooms stand below once more, each as a whole.
    #[serde(flatten, serialize_with = "beside_each_other")]
    rooms: [Room; 2],
    room_a: Room,
    room_b: Room,
    /// A supplier has several rooms with this name. Somebody has to look at them, but nobody can accept the pair.
    ambiguous: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    decided_by: Option<String>,
    #[serde(serialize_with = "json::whole_seconds", skip_serializing_if = "Option::is_none")]
    decided_at: Option<Timestamp>,
}

/// The best `limit` pairs with a status.
pub async fn room_queue(status: &str, limit: u64) -> Result<RoomQueue> {
    let proposals = mapping_proposals::page(Entity::Room, status, 0, limit).await?;
    let ids: Vec<&str> = proposals.iter().flat_map(|pair| [&*pair.id_a, &*pair.id_b]).collect();
    let rooms = room_proposals::rooms(&ids).await?.into_iter();
    let rooms: HashMap<String, Room> = rooms.map(|room| (room.canonical_room_id.clone(), room)).collect();
    let proposals = proposals
        .into_iter()
        .map(|proposal| RoomProposal::new(proposal, &rooms));
    let proposals: Vec<RoomProposal> = proposals.collect();
    Ok(RoomQueue {
        total: mapping_proposals::count(Entity::Room, status).await?,
        returned: proposals.len(),
        proposals,
    })
}

/// Whether a pair of rooms only says that a supplier has several rooms with one name.
pub(crate) fn is_ambiguous(signals: &[String]) -> bool {
    let labels = [RoomSignal::Ambiguous, RoomSignal::AmbiguousDuplicate].map(RoomSignal::label);
    signals.iter().any(|signal| labels.contains(&signal.as_str()))
}

impl RoomProposal {
    fn new(proposal: Proposal, rooms: &HashMap<String, Room>) -> Self {
        let room = |id: &str| {
            rooms.get(id).cloned().unwrap_or_else(|| Room {
                canonical_room_id: id.to_owned(),
                ..Room::default()
            })
        };
        let (room_a, room_b) = (room(&proposal.id_a), room(&proposal.id_b));
        // Both are in one hotel, unless one of them is gone.
        let hotel = if room_a.hotel_id.is_empty() { &room_b } else { &room_a };
        Self {
            canonical_hotel_id: hotel.hotel_id.clone(),
            hotel_name: hotel.hotel_name.clone(),
            rooms: [room_a.clone(), room_b.clone()],
            room_a,
            room_b,
            ambiguous: is_ambiguous(&proposal.signals),
            id: proposal.id,
            entity_type: proposal.entity_type,
            id_a: proposal.id_a,
            id_b: proposal.id_b,
            score: proposal.score,
            signals: proposal.signals,
            status: proposal.status,
            created_at: proposal.created_at,
            decided_by: proposal.decided_by,
            decided_at: proposal.decided_at,
        }
    }
}

/// How many pairs a look at some hotels has found, by the way it found them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct FoundRooms {
    /// The two have the same name.
    pub exact: usize,
    pub similar: usize,
    /// Rooms that a supplier lists more than once under an ambiguous name.
    pub duplicate: usize,
    pub ambiguous: usize,
    /// Pairs that need nobody's decision. They are not in the queue: the next [`RoomRun`](crate::RoomRun) merges them.
    pub would_apply: usize,
    /// The rooms of the suppliers that were compared.
    pub total_candidates: usize,
}

/// Looks for the same rooms in one hotel, or in the first hotels, and puts the pairs that somebody has to decide into the
/// queue. It compares at most `limit` rooms of the suppliers, and merges nothing.
pub async fn propose_rooms(hotel_id: Option<&str>, limit: u64) -> Result<FoundRooms> {
    let mut rooms = room_candidates::candidates(hotel_id, limit + 1).await?;
    if rooms.len() as u64 > limit
        && let Some(cut) = rooms.pop()
    {
        // The rooms of this hotel are not all there, and one that is missing can contradict what the others seem to say.
        let hotel_id = cut.canonical_hotel_id;
        rooms.retain(|room| room.canonical_hotel_id != hotel_id);
        if rooms.is_empty() {
            let message = format!("hotel {hotel_id} alone has more than {limit} rooms; raise the limit");
            return Err(invalid("limit", message));
        }
    }
    let rows: Vec<RoomRow> = rooms.into_iter().map(row).collect();
    let policy = RoomPolicy {
        auto_apply: None,
        hold: Vec::new(),
        rejected: mapping_proposals::rejected_pairs(Entity::Room)
            .await?
            .into_iter()
            .collect(),
    };
    let candidates = candidates(&rows);
    let decision = RoomDecision::new(&candidates, &policy);

    let survivors = Survivors::default();
    let found = decision.review_rows(&survivors).into_iter().map(|row| Found {
        id_a: row.id_a,
        id_b: row.id_b,
        score: row.score,
        signals: row.signals.iter().map(|signal| signal.label()).collect(),
    });
    mapping_proposals::propose(Entity::Room, &found.collect::<Vec<_>>()).await?;

    let tally = &decision.tally;
    Ok(FoundRooms {
        exact: tally.exact_name,
        similar: tally.similar_name,
        duplicate: tally.duplicates,
        ambiguous: tally.ambiguous,
        would_apply: tally.would_merge,
        total_candidates: rows.len(),
    })
}
