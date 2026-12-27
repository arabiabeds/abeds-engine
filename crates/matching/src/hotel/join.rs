//! Codes that name the other record. They are joins, not guesses, and settle a pair at 1.
//!
//! The kinds, in the order they are asked: a code a supplier declares, a reference read out of a
//! record's content, a Giata code. A join ends the scoring, so no floor and no cap comes after it
//! and the two kinds of supplier code answer to guards of their own. The Giata code answers to
//! none, as in Go.

use super::floors::{FAR_M, ONE_DOOR_M};
use super::pair::Pair;
use super::signal::Signal;
use crate::Candidate;

impl Pair<'_> {
    /// The code that joins the pair. `codes` and `giata` say which kinds count; a reference goes
    /// with the declared codes.
    pub(super) fn join(&self, codes: bool, giata: bool) -> Option<Signal> {
        let (a, b) = (&self.a.candidate, &self.b.candidate);
        let holds = self.join_holds();
        if codes && holds && same_external_code(a, b) {
            Some(Signal::ExternalCode)
        } else if codes && (holds || self.tolerates_type()) && (refers_to(a, b) || refers_to(b, a)) {
            Some(Signal::SourceRef)
        } else if giata && !a.giata_code.is_empty() && a.giata_code == b.giata_code {
            Some(Signal::Giata)
        } else {
            None
        }
    }

    /// Whether nothing in the records contradicts a code. A join skips every cap, so what the caps
    /// exist for is checked before it; a contradicted pair is blended instead.
    ///
    /// "Warwick Mansions 7" and "Warwick Mansions 8" share a reference that is wrong about which
    /// unit it names. A pair without a trusted distance is not held against the code.
    fn join_holds(&self) -> bool {
        !self.distance.is_beyond(FAR_M) && !self.unit_conflict && self.same_type && !self.country_mismatch
    }

    /// Suppliers label one property "B&B" and "Hotel". A source ref may stand across the type when
    /// the records are at one door and share a number.
    ///
    /// Both are asked for because each alone let more wrong pairs through: an owner's hotel and the
    /// apartments next door often share a phone and a set of photos.
    fn tolerates_type(&self) -> bool {
        !self.same_type
            && !self.country_mismatch
            && !self.unit_conflict
            && self.distance.is_within(ONE_DOOR_M)
            && self.phones_agree()
    }
}

/// Whether a code of one side is the other's canonical id, or both have one code at one supplier.
fn same_external_code(a: &Candidate, b: &Candidate) -> bool {
    let names = |from: &Candidate, to: &Candidate| from.external_codes.values().any(|code| *code == to.hotel_id);
    let mut codes = a.external_codes.iter();
    names(a, b) || names(b, a) || codes.any(|(key, code)| !code.is_empty() && b.external_codes.get(key) == Some(code))
}

/// Whether `a` refers to `b` by the code `b`'s own supplier gives it. A reference is a claim about
/// another supplier's catalogue, so only that supplier's own code confirms it: two equal refs only
/// say both were copied from a third record.
fn refers_to(a: &Candidate, b: &Candidate) -> bool {
    let code = a.source_refs.get(&b.supplier).filter(|code| !code.is_empty());
    !b.supplier.is_empty() && code.is_some_and(|code| b.external_codes.get(&b.supplier) == Some(code))
}
