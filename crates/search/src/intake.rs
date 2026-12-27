//! From a supplier's answer to a pool.
//!
//! What the engine itself knows about an offer is added here, in the same way for every supplier: an
//! id a client can quote it by and our own type of each tax. Everything else is kept as the supplier
//! sent it.

use abeds_supplier as supplier;

use crate::catalogue::Candidates;
use crate::offer::{BedOption, CancelPenalty, Offer, TaxLine};
use crate::tax_labels::TaxLabels;
use crate::{Pool, PoolBuilder};

/// Collects the offers of one supplier call. An offer that cannot be shown is left out: see
/// [`PoolBuilder::add`].
pub(crate) fn pool(offers: &[supplier::Offer], candidates: &Candidates, tax_labels: &TaxLabels) -> Pool {
    let mut pool = PoolBuilder::new(candidates);
    for offer in offers {
        // The rooms of a party are few. An index beyond a byte names none of them.
        let room_indexes: Result<Vec<u8>, _> = offer.room_indexes.iter().map(|&index| index.try_into()).collect();
        let Ok(room_indexes) = room_indexes else {
            tracing::warn!(supplier = offer.supplier_code, "an offer for a room nobody asked for");
            continue;
        };
        let id = pool.new_id();
        // The first bed option is the offer itself, so it has the offer's id and State.
        let bed_ids: Vec<String> = (1..offer.bed_options.len()).map(|_| pool.new_id()).collect();
        let bed_ids = std::iter::once(&id).chain(&bed_ids);
        let beds = offer.bed_options.iter().zip(bed_ids);
        let further_states = offer.bed_options.iter().skip(1).map(|bed| &*bed.state);
        let states: Vec<&[u8]> = std::iter::once(&*offer.state).chain(further_states).collect();

        let ours = Offer {
            supplier_code: &offer.supplier_code,
            property_id: &offer.property_id,
            source_room_id: &offer.room_id,
            room_name: &offer.room_name,
            rate_id: &offer.rate_id,
            offer_id: &id,
            refundable: offer.refundable,
            refundability: offer.refundability,
            total_amount: offer.total_amount,
            currency: &offer.currency,
            confirmation: offer.confirmation,
            board: offer.board,
            board_name: &offer.board_name,
            expires_at: offer.expires_at,
            cancel_penalties: offer.cancel_penalties.iter().map(penalty).collect(),
            tax_lines: offer
                .tax_lines
                .iter()
                .map(|line| tax_line(offer, line, tax_labels))
                .collect(),
            remarks: offer.remarks.iter().map(|remark| &**remark).collect(),
            room_indexes,
            bed_options: beds
                .map(|(bed, id)| BedOption {
                    rate_id: id,
                    description: &bed.description,
                })
                .collect(),
        };
        pool.add(&ours, &states);
    }
    pool.finish()
}

fn penalty(penalty: &supplier::CancelPenalty) -> CancelPenalty<'_> {
    CancelPenalty {
        start: &penalty.start,
        end: &penalty.end,
        amount: penalty.amount,
        percent: penalty.percent,
        // A negative number of nights charges nothing, like none.
        nights: penalty.nights.clamp(0, u32::MAX.into()) as u32,
        currency: &penalty.currency,
    }
}

fn tax_line<'a>(offer: &supplier::Offer, line: &'a supplier::TaxLine, labels: &'a TaxLabels) -> TaxLine<'a> {
    let (tax_type, category) = labels.find(&offer.supplier_code, &line.name);
    TaxLine {
        kind: &line.kind,
        name: &line.name,
        description: &line.description,
        amount: line.amount,
        currency: &line.currency,
        included: line.included,
        local_amount: line.local_amount,
        local_currency: &line.local_currency,
        tax_type,
        category,
    }
}
