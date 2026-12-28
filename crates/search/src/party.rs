//! What a hotel costs for the requested party.
//!
//! This is the one definition of a hotel's price. The recommended order, the price facet, the price
//! tags and the content a hotel shows all follow from it.

use std::collections::BTreeMap;

use crate::answer::Room;
use crate::money::round2;

/// The cheapest way to book the whole party at one hotel.
#[derive(Debug, PartialEq)]
pub(crate) struct Selection<'a> {
    pub nightly: f64,
    pub total: f64,
    /// The supplier property whose rates make up the price. The hotel shows its content.
    pub property_id: &'a str,
}

/// The cheapest nightly and total rate found for one requested room.
type Slot = Option<(f64, f64)>;

/// The cheapest rate that prices every requested room or, per supplier property, the sum of the
/// cheapest rate of each room, whichever is lower. The first one wins a tie. `None` means that no
/// selection covers every requested room.
///
/// Rooms are never summed across supplier properties, because one booking goes to one supplier.
///
/// Nightly rates are compared as plain numbers. A rate that could not be converted is still in its
/// supplier's currency and is compared like the others, as in Go.
pub(crate) fn cheapest<'a>(rooms: &[Room<'a>], party: usize) -> Option<Selection<'a>> {
    let party = party.max(1);
    let mut best: Option<Selection> = None;
    // In order of supplier and property, so that a tie does not depend on who answered first.
    let mut per_member: BTreeMap<(&str, &'a str), Vec<Slot>> = BTreeMap::new();
    for rate in rooms.iter().flat_map(|room| &room.rates) {
        match rate.room_indexes[..] {
            [] => keep_cheaper(
                &mut best,
                Selection {
                    nightly: rate.nightly_rate,
                    total: rate.total_rate,
                    property_id: rate.property_id,
                },
            ),
            // One requested room. A search for one room has no such rates: there every offer prices
            // the whole party.
            [index] if party > 1 && usize::from(index) < party => {
                let member = (rate.member_supplier, rate.property_id);
                let slot = &mut per_member.entry(member).or_insert_with(|| vec![None; party])[usize::from(index)];
                if slot.is_none_or(|(nightly, _)| rate.nightly_rate < nightly) {
                    *slot = Some((rate.nightly_rate, rate.total_rate));
                }
            }
            // A rate for some of several rooms, or for a room beyond the party, is no part of a
            // selection.
            _ => {}
        }
    }
    for ((_, property_id), slots) in per_member {
        // A room without a rate ends the fold: this property cannot take the whole party.
        let sum = slots.into_iter().try_fold((0.0, 0.0), |(nightly, total), slot| {
            slot.map(|(n, t)| (nightly + n, total + t))
        });
        if let Some((nightly, total)) = sum {
            keep_cheaper(
                &mut best,
                Selection {
                    // Summing cents as floats leaves a tail (0.1 + 0.2), so the sum is rounded
                    // again.
                    nightly: round2(nightly),
                    total: round2(total),
                    property_id,
                },
            );
        }
    }
    best
}

/// Only a strictly cheaper candidate replaces the best, so the first of two equal ones stays.
fn keep_cheaper<'a>(best: &mut Option<Selection<'a>>, candidate: Selection<'a>) {
    if best.as_ref().is_none_or(|best| candidate.nightly < best.nightly) {
        *best = Some(candidate);
    }
}
