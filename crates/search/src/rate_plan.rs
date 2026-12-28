//! One supplier offer as a rate plan.
//!
//! The plan is written in the supplier's own currency first and converted in place afterwards, so
//! an offer that cannot be converted is still a complete plan.
//!
//! A rate of test mode is made again from its id, because its offer carries only the price.

use std::borrow::Cow;

use abeds_foundation::json::parse_rfc3339;
use jiff::Timestamp;

use crate::answer::RatePlan;
use crate::fx::normalize;
use crate::hotel::known_star;
use crate::money::round2;
use crate::offer::{Board, CancelPenalty, Offer, Refundability, TaxLine};
use crate::sandbox::{self, Stay, TestRate};
use crate::{FxTable, Request, Search};

/// Presents one supplier offer in the requested currency. An amount without a rate stays in the
/// supplier's own currency.
pub(crate) fn rate_plan<'a>(offer: &Offer<'a>, search: &Search<'a>) -> RatePlan<'a> {
    let request = search.request;
    // The boolean decides only for a supplier that states nothing finer.
    let refundability = offer.refundability.unwrap_or(Refundability::of(offer.refundable));
    let cancellation_policy = if refundability == Refundability::PartiallyRefundable {
        "Partially refundable. The supplier's cancellation terms apply."
    } else if offer.refundable && request.best_rate_only {
        // The best-price view does not even hint at a supplier.
        "Refundable. Cancellation terms apply."
    } else if offer.refundable {
        "Refundable. The supplier's cancellation terms apply."
    } else {
        "Non-refundable. No refund is available for cancellation or no-show."
    };
    let cancel_penalties = own_penalties(offer);
    let (taxes, due) = tax_totals(&offer.tax_lines, offer.currency);
    let has_taxes = !offer.tax_lines.is_empty();
    let mut plan = RatePlan {
        rate_id: offer.rate_id,
        offer_id: offer.offer_id,
        name: offer.room_name,
        supplier_code: offer.supplier_code,
        refundable: offer.refundable,
        cancellation_policy: cancellation_policy.into(),
        cancel_deadline: free_until(&cancel_penalties),
        nightly_rate: round2(per_night(offer.total_amount, request)),
        total_rate: round2(offer.total_amount),
        currency: offer.currency,
        supplier_currency: offer.currency,
        supplier_total_rate: round2(offer.total_amount),
        taxes_and_fees: round2(taxes),
        total_with_taxes: if has_taxes {
            round2(offer.total_amount + due)
        } else {
            0.0
        },
        includes_breakfast: offer.board.is_some_and(|board| board != Board::RoomOnly),
        includes_wifi: false,
        board_type: offer.board,
        board_name: offer.board_name,
        refundability,
        cancel_penalties,
        payment_type: "",
        confirmation: offer.confirmation,
        tax_lines: own_tax_lines(offer),
        due_at_property: round2(due),
        remarks: offer.remarks.clone(),
        bed_type: offer.bed_options.first().map_or("", |bed| bed.description),
        bed_options: offer.bed_options.clone(),
        room_indexes: offer.room_indexes.clone(),
        property_id: offer.property_id,
        member_supplier: offer.supplier_code,
    };
    if let Some(rate) = test_rate(offer, search) {
        fill_from_test_rate(&mut plan, rate, offer, request);
    }
    convert(&mut plan, offer, request, search.fx);
    plan
}

/// The test rate behind an offer. An offer whose id is known but whose price is another one is not
/// taken for it.
fn test_rate(offer: &Offer, search: &Search) -> Option<TestRate> {
    let property = search.catalogue.properties.get(offer.property_id);
    let stay = Stay {
        property_id: offer.property_id,
        room_id: offer.source_room_id,
        star: property.and_then(|property| known_star(property.star)).unwrap_or(0.0),
        checkin: search.request.checkin,
        nights: search.request.nights,
    };
    sandbox::find(&stay, offer.rate_id).filter(|rate| rate.total == offer.total_amount)
}

/// Adds what the test rate states. Whatever the offer states itself stays as it is.
fn fill_from_test_rate<'a>(plan: &mut RatePlan<'a>, rate: TestRate, offer: &Offer<'a>, request: &'a Request) {
    plan.name = rate.name();
    plan.cancellation_policy = rate.cancellation_policy().into();
    plan.nightly_rate = rate.nightly;
    plan.includes_wifi = rate.includes_wifi;
    plan.payment_type = rate.payment_type;
    if offer.board.is_none() {
        plan.board_type = Some(rate.board);
        plan.includes_breakfast = rate.board != Board::RoomOnly;
    }
    if offer.refundability.is_none() {
        plan.refundability = Refundability::of(rate.is_refundable());
    }
    if offer.tax_lines.is_empty() {
        plan.taxes_and_fees = rate.taxes;
        plan.total_with_taxes = rate.total_with_taxes;
    }
    if offer.cancel_penalties.is_empty() {
        plan.cancel_deadline = rate.cancel_deadline.into();
    }
    if offer.currency.is_empty() {
        plan.currency = sandbox::DEFAULT_CURRENCY;
    } else if normalize(offer.currency) == *request.currency {
        plan.currency = &request.currency;
    }
}

/// Not rounded: the caller rounds once, after any conversion. The rounded rate times the nights can
/// therefore miss the total by cents.
fn per_night(total: f64, request: &Request) -> f64 {
    if request.nights > 0 {
        total / f64::from(request.nights)
    } else {
        total
    }
}

/// A term that names no currency is in the offer's.
fn or_offer_currency<'a>(currency: &'a str, offer: &Offer<'a>) -> &'a str {
    if currency.is_empty() { offer.currency } else { currency }
}

fn own_penalties<'a>(offer: &Offer<'a>) -> Vec<CancelPenalty<'a>> {
    let own = |p: &CancelPenalty<'a>| CancelPenalty {
        currency: or_offer_currency(p.currency, offer),
        ..*p
    };
    offer.cancel_penalties.iter().map(own).collect()
}

fn own_tax_lines<'a>(offer: &Offer<'a>) -> Vec<TaxLine<'a>> {
    let own = |line: &TaxLine<'a>| TaxLine {
        currency: or_offer_currency(line.currency, offer),
        ..*line
    };
    offer.tax_lines.iter().map(own).collect()
}

/// All taxes, and the part paid at the property on top of the total. A line in another currency is
/// listed on the plan but not summed, because the sum would have no unit.
fn tax_totals(lines: &[TaxLine], currency: &str) -> (f64, f64) {
    let (mut all, mut due) = (0.0, 0.0);
    for line in lines {
        if !line.currency.is_empty() && !line.currency.trim().eq_ignore_ascii_case(currency.trim()) {
            continue;
        }
        all += line.amount;
        if !line.included {
            due += line.amount;
        }
    }
    (all, due)
}

/// Restates the plan in the requested currency, or leaves it alone when the offer's currency has no
/// rate.
///
/// The totals are converted from the supplier's exact amount, the tax figures from their rounded
/// ones. Go does the same, and rounding at another step moves a cent. A tax line or a penalty in a
/// currency without a rate stays in its own currency.
fn convert<'a>(plan: &mut RatePlan<'a>, offer: &Offer, request: &'a Request, fx: &FxTable) {
    let wanted: &'a str = &request.currency;
    if wanted.is_empty() || normalize(offer.currency) == wanted {
        return;
    }
    let Some(total) = fx.convert(offer.total_amount, offer.currency, wanted) else {
        return;
    };
    plan.total_rate = round2(total);
    if request.nights > 0 {
        plan.nightly_rate = round2(per_night(total, request));
    }
    for amount in [
        &mut plan.total_with_taxes,
        &mut plan.taxes_and_fees,
        &mut plan.due_at_property,
    ] {
        if *amount != 0.0
            && let Some(converted) = fx.convert(*amount, offer.currency, wanted)
        {
            *amount = round2(converted);
        }
    }
    for line in &mut plan.tax_lines {
        if normalize(line.currency) != wanted
            && let Some(amount) = fx.convert(line.amount, line.currency, wanted)
        {
            line.amount = round2(amount);
            line.currency = wanted;
        }
    }
    for penalty in &mut plan.cancel_penalties {
        // A window that costs a percentage or nights has no amount to convert, only a label to set.
        if penalty.amount == 0.0 || normalize(penalty.currency) == wanted {
            penalty.currency = wanted;
        } else if let Some(amount) = fx.convert(penalty.amount, penalty.currency, wanted) {
            penalty.amount = round2(amount);
            penalty.currency = wanted;
        }
    }
    plan.currency = wanted;
}

/// The start of the earliest window that charges anything, or empty. A window with an unreadable
/// start is passed over here; `cancels_free` still sees that it charges.
pub fn free_until<'a>(penalties: &[CancelPenalty<'a>]) -> Cow<'a, str> {
    let charging = penalties.iter().filter(|p| p.charges());
    let starts = charging.filter_map(|p| Some((parse_rfc3339(p.start)?, p.start)));
    // `min_by_key` keeps the first of equal starts.
    starts
        .min_by_key(|(at, _)| *at)
        .map(|(_, text)| without_fraction(text))
        .unwrap_or_default()
}

/// Spells a timestamp that [`parse_rfc3339`] took the way Go writes it: no fraction, and `Z` for
/// UTC. Any other offset stays: the time is not moved to UTC.
fn without_fraction(text: &str) -> Cow<'_, str> {
    // Already spelled like `2027-01-01T00:00:00Z`.
    if text.len() == 20 {
        return text.into();
    }
    let (seconds, rest) = text.split_at(19);
    let zone = match &rest[rest.find(['Z', '+', '-']).unwrap_or(rest.len())..] {
        "+00:00" | "-00:00" => "Z",
        zone => zone,
    };
    format!("{seconds}{zone}").into()
}

/// Whether the stated terms let the rate be cancelled free of charge now.
///
/// A refundable rate without stated terms is unknown, so it does not count: some suppliers state
/// them only with the quote. A partially refundable rate never counts.
pub(crate) fn cancels_free(plan: &RatePlan, now: Timestamp) -> bool {
    if plan.refundability != Refundability::Refundable {
        return false;
    }
    if !plan.cancel_deadline.is_empty() {
        return parse_rfc3339(&plan.cancel_deadline).is_some_and(|deadline| now < deadline);
    }
    // Without a deadline it is free only if windows are stated and none of them charges.
    !plan.cancel_penalties.is_empty() && !plan.cancel_penalties.iter().any(CancelPenalty::charges)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::request::Draft;
    use crate::{Audience, Catalogue, SupplierPriority};

    fn penalty(start: &str, amount: f64) -> CancelPenalty<'_> {
        CancelPenalty {
            start,
            amount,
            ..Default::default()
        }
    }

    #[test]
    fn the_deadline_is_the_first_window_that_charges() {
        let windows = [
            penalty("2027-01-01T00:00:00Z", 0.0),
            penalty("2027-03-01T00:00:00Z", 50.0),
            penalty("2027-02-01T00:00:00.500+03:00", 10.0),
        ];
        assert_eq!(&*free_until(&windows), "2027-02-01T00:00:00+03:00");
        assert_eq!(&*free_until(&windows[..1]), "");
        // Not Go's format, so it is no deadline.
        assert_eq!(&*free_until(&[penalty("2027-02-01 00:00:00Z", 10.0)]), "");
        assert_eq!(
            &*free_until(&[penalty("2027-02-01T00:00:00.5-00:00", 10.0)]),
            "2027-02-01T00:00:00Z"
        );
    }

    #[test]
    fn amounts_and_penalties_convert_together() {
        let offer = Offer {
            total_amount: 300.0,
            currency: "EUR",
            refundable: true,
            cancel_penalties: vec![penalty("2027-03-01T00:00:00Z", 90.0)],
            ..Default::default()
        };
        let fx = FxTable::new([("USD", 1.0), ("EUR", 0.9)]);
        let draft = Draft {
            checkin: "2027-03-01".to_owned(),
            checkout: "2027-03-04".to_owned(),
            currency: "USD".to_owned(),
            destination: "Dubai".to_owned(),
            ..Default::default()
        };
        let request = draft.check(jiff::civil::date(2027, 1, 1)).unwrap();
        let search = Search {
            catalogue: &Catalogue::default(),
            request: &request,
            fx: &fx,
            priority: &SupplierPriority::default(),
            audience: Audience::Operator,
            now: Timestamp::UNIX_EPOCH,
        };
        let plan = rate_plan(&offer, &search);
        assert_eq!((plan.total_rate, plan.nightly_rate), (333.33, 111.11));
        assert_eq!(
            (plan.cancel_penalties[0].amount, plan.cancel_penalties[0].currency),
            (100.0, "USD")
        );
        assert_eq!((plan.supplier_total_rate, plan.supplier_currency), (300.0, "EUR"));
    }
}
