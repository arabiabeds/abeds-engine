//! The hotels that a run holds against each other, as the matching reads them.

use std::collections::{HashMap, HashSet};

use abeds_db::Result;
use abeds_db::hotel_candidates::{self, Asked, Member};
use abeds_matching::geo::Point;
use abeds_matching::{Candidate, Cluster};

/// A hotel that another one could be, and the property that it was found by.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Found {
    pub hotel_id: String,
    pub property_id: String,
}

/// The hotels with these ids, each seen from its property of `supplier`: the one with the lowest id when it has two.
pub(super) async fn sources(hotel_ids: &[impl AsRef<str> + Sync], supplier: &str) -> Result<Vec<Cluster>> {
    let members = hotel_candidates::members(hotel_ids).await?;
    let hotels = members.chunk_by(|a, b| a.hotel_id == b.hotel_id);
    Ok(hotels
        .map(|members| {
            let (own, others): (Vec<_>, Vec<_>) = members.iter().cloned().partition(|m| m.supplier == supplier);
            let mut members = own.into_iter().chain(others).map(candidate);
            Cluster {
                anchor: members.next().unwrap_or_default(),
                others: members.collect(),
            }
        })
        .collect())
}

/// Each of these hotels as it is seen from the property that it was found by. One that is gone meanwhile is missing.
pub(super) async fn read(found: HashSet<&Found>) -> Result<HashMap<&Found, Cluster>> {
    let hotel_ids: HashSet<&str> = found.iter().map(|found| found.hotel_id.as_str()).collect();
    let mut hotels: HashMap<String, Vec<Candidate>> = HashMap::new();
    for member in hotel_candidates::members(&Vec::from_iter(hotel_ids)).await? {
        hotels
            .entry(member.hotel_id.clone())
            .or_default()
            .push(candidate(member));
    }
    let seen = found.into_iter().filter_map(|found| {
        let mut others = hotels.get(&found.hotel_id)?.clone();
        let at = others
            .iter()
            .position(|member| member.property_id == found.property_id)?;
        let anchor = others.remove(at);
        Some((found, Cluster { anchor, others }))
    });
    Ok(seen.collect())
}

fn candidate(member: Member) -> Candidate {
    let is_known = !member.supplier.is_empty() && !member.supplier_code.is_empty();
    let own_code = is_known.then(|| (member.supplier.clone(), member.supplier_code));
    Candidate {
        hotel_id: member.hotel_id,
        property_id: member.property_id,
        supplier: member.supplier,
        name: member.name,
        city: member.city,
        country_code: member.country_code,
        postal_code: member.postal_code,
        address: member.address,
        position: Point::new(member.latitude, member.longitude),
        star_rating: member.star_rating,
        phone: member.phone,
        giata_code: String::new(),
        external_codes: own_code.into_iter().collect(),
        source_refs: member.source_refs,
    }
}

/// How the counterparts of a hotel are looked for at `supplier`. `None` when nothing is known that they could be found by.
pub(super) fn asked<'c>(hotel: &'c Cluster, supplier: &str) -> Option<Asked<'c>> {
    let anchor = &hotel.anchor;
    // A hotel on the equator has a latitude of 0. Few have one, and far more have half a position.
    let position = anchor.position.map(Point::degrees);
    let position = position.filter(|(latitude, longitude)| *latitude != 0.0 && *longitude != 0.0);
    let reference = anchor.source_refs.get(supplier).map_or("", String::as_str);
    if position.is_none() && anchor.city.is_empty() && anchor.name.is_empty() && reference.is_empty() {
        return None;
    }
    let (latitude, longitude) = position.unzip();
    Some(Asked {
        hotel_id: hotel.hotel_id(),
        name: &anchor.name,
        city: &anchor.city,
        latitude,
        longitude,
        reference,
        suppliers: hotel.suppliers().into_iter().collect(),
    })
}
