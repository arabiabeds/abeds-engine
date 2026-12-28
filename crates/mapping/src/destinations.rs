//! The queue of the pairs of destinations: a supplier's region, and the place of ours that it may be.

use std::collections::HashMap;

use abeds_db::Result;
use abeds_db::canonical_merges::Entity;
use abeds_db::destination_proposals::{self, Place};
use abeds_db::mapping_proposals::{self, ACCEPTED, AUTO_APPLIED, PENDING, Proposal, REJECTED, SUPERSEDED};
use abeds_foundation::json;
use jiff::Timestamp;
use serde::Serialize;

use crate::one_of;

const STATUSES: [&str; 5] = [PENDING, ACCEPTED, REJECTED, AUTO_APPLIED, SUPERSEDED];

#[derive(Debug, Serialize)]
pub struct DestinationQueue {
    /// How many pairs have the status.
    pub total: u64,
    pub returned: usize,
    pub limit: u64,
    pub offset: u64,
    pub proposals: Vec<DestinationProposal>,
}

#[derive(Debug, Serialize)]
pub struct DestinationProposal {
    id: i64,
    score: f64,
    signals: Vec<String>,
    status: String,
    #[serde(serialize_with = "json::whole_seconds")]
    created_at: Timestamp,
    #[serde(skip_serializing_if = "Option::is_none")]
    decided_by: Option<String>,
    #[serde(serialize_with = "json::whole_seconds", skip_serializing_if = "Option::is_none")]
    decided_at: Option<Timestamp>,
    /// Either of the two keeps nothing but its id once it became part of another place.
    zone: Place,
    target: Place,
}

/// One page of the pairs with a status, the best score first.
pub async fn destination_queue(status: &str, offset: u64, limit: u64) -> Result<DestinationQueue> {
    one_of("status", status, &STATUSES, |status| status)?;
    let proposals = mapping_proposals::page(Entity::Destination, status, offset, limit).await?;
    let ids: Vec<&str> = proposals.iter().flat_map(|pair| [&*pair.id_a, &*pair.id_b]).collect();
    let places = destination_proposals::places(&ids).await?.into_iter();
    let places: HashMap<String, Place> = places.map(|place| (place.destination_id.clone(), place)).collect();
    let place = |id: String| {
        places.get(&id).cloned().unwrap_or_else(|| Place {
            destination_id: id,
            ..Place::default()
        })
    };
    let shown = |proposal: Proposal| DestinationProposal {
        id: proposal.id,
        score: proposal.score,
        signals: proposal.signals,
        status: proposal.status,
        created_at: proposal.created_at,
        decided_by: proposal.decided_by,
        decided_at: proposal.decided_at,
        zone: place(proposal.id_a),
        target: place(proposal.id_b),
    };
    let proposals: Vec<DestinationProposal> = proposals.into_iter().map(shown).collect();
    Ok(DestinationQueue {
        total: mapping_proposals::count(Entity::Destination, status).await?,
        returned: proposals.len(),
        limit,
        offset,
        proposals,
    })
}
