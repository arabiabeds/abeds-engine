//! A pair of rooms that may be one, which pass found it and what speaks for and against it.

use super::candidate::RoomCandidate;
use super::plan::{RejectedPairs, plan_rooms};

/// The pass that found a pair, in the order the passes run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RoomClass {
    /// The rooms share a normalised name.
    ExactName,
    /// One supplier's room carries the other supplier's room id.
    RoomCode,
    /// The names are equal once the board and the filler words are dropped.
    BaseName,
    SimilarName,
}

/// Why a pair was proposed, and what stands against it. Stored by its label.
///
/// The mismatches are the differences that lowered a similar-name score.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RoomSignal {
    /// The first signal of a proposal, except that `OneSupplier` comes before it.
    Pass(RoomClass),
    /// Two rooms of one supplier, found by their names alone.
    OneSupplier,
    /// Two rooms of one supplier that differ by the board only.
    BoardVariant,
    /// Another room of the same supplier is nearly as good a match.
    Contested,
    /// Both names state a class and agree on it. `View` and `BedType` are read the same way.
    Class,
    View,
    BedType,
    NumberMismatch,
    UnitMismatch,
    ViewMismatch,
    SmokingMismatch,
    AccessibleMismatch,
    GenderMismatch,
    BedMismatch,
    TypeMismatch,
    WingMismatch,
    BathMismatch,
    NegationMismatch,
    /// A word of one name stands where the other has a different one.
    WordMismatch,
    /// A supplier holds the name in several rooms. Written together with `AmbiguousDuplicate`, in
    /// place of a pass.
    Ambiguous,
    AmbiguousDuplicate,
}

impl RoomClass {
    /// The class with a label. `None` when there is none.
    pub fn parse(label: &str) -> Option<Self> {
        let all = [Self::ExactName, Self::RoomCode, Self::BaseName, Self::SimilarName];
        all.into_iter().find(|class| class.label() == label)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::ExactName => "exact_name",
            Self::RoomCode => "room_code",
            Self::BaseName => "base_name",
            Self::SimilarName => "similar_name",
        }
    }
}

impl RoomSignal {
    /// The stored name. The rows already written carry it, so it is never changed.
    pub fn label(self) -> &'static str {
        match self {
            Self::Pass(class) => class.label(),
            Self::OneSupplier => "intra_supplier",
            Self::BoardVariant => "board_variant",
            Self::Contested => "contested",
            Self::Class => "class",
            Self::View => "view",
            Self::BedType => "bed_type",
            Self::NumberMismatch => "number_mismatch",
            Self::UnitMismatch => "unit_mismatch",
            Self::ViewMismatch => "view_mismatch",
            Self::SmokingMismatch => "smoking_mismatch",
            Self::AccessibleMismatch => "accessible_mismatch",
            Self::GenderMismatch => "gender_mismatch",
            Self::BedMismatch => "bed_mismatch",
            Self::TypeMismatch => "type_mismatch",
            Self::WingMismatch => "wing_mismatch",
            Self::BathMismatch => "bath_mismatch",
            Self::NegationMismatch => "negation_mismatch",
            Self::WordMismatch => "word_mismatch",
            Self::Ambiguous => "ambiguous",
            Self::AmbiguousDuplicate => "ambiguous_duplicate",
        }
    }
}

/// A merge of two canonical rooms of one hotel.
#[derive(Clone, Debug)]
pub struct RoomProposal<'a> {
    pub hotel_id: &'a str,
    pub class: RoomClass,
    /// The lower of the two room ids, so a pair has one key however it was found.
    pub id_a: &'a str,
    pub id_b: &'a str,
    /// The name each room is shown by.
    pub a: &'a RoomCandidate<'a>,
    pub b: &'a RoomCandidate<'a>,
    pub score: f64,
    pub signals: Vec<RoomSignal>,
    /// Both rooms hold one supplier: a fold of its own listings, never an operator's question.
    pub same_supplier: bool,
}

impl<'a> RoomProposal<'a> {
    pub(super) fn new(
        hotel_id: &'a str,
        class: RoomClass,
        a: &'a RoomCandidate<'a>,
        b: &'a RoomCandidate<'a>,
        score: f64,
        signals: Vec<RoomSignal>,
    ) -> Self {
        let (a, b) = if a.room_id() <= b.room_id() { (a, b) } else { (b, a) };
        let (id_a, id_b) = (a.room_id(), b.room_id());
        Self {
            hotel_id,
            class,
            id_a,
            id_b,
            a,
            b,
            score,
            signals,
            same_supplier: false,
        }
    }

    pub(super) fn is_contested(&self) -> bool {
        self.signals.contains(&RoomSignal::Contested)
    }
}

/// The rooms that share a name, sorted by hotel and room id. A name one supplier holds twice in the
/// hotel is ambiguous and proposes nothing.
pub fn propose_exact_rooms<'a>(candidates: &'a [RoomCandidate<'a>], rejected: &RejectedPairs) -> Vec<RoomProposal<'a>> {
    proposals_of(RoomClass::ExactName, candidates, rejected)
}

/// The rooms no stronger pass joined whose names are alike, sorted by hotel and room id.
pub fn propose_similar_rooms<'a>(
    candidates: &'a [RoomCandidate<'a>],
    rejected: &RejectedPairs,
) -> Vec<RoomProposal<'a>> {
    proposals_of(RoomClass::SimilarName, candidates, rejected)
}

fn proposals_of<'a>(
    class: RoomClass,
    candidates: &'a [RoomCandidate<'a>],
    rejected: &RejectedPairs,
) -> Vec<RoomProposal<'a>> {
    let plans = plan_rooms(candidates, rejected);
    let all = plans.into_iter().flat_map(|plan| plan.proposals);
    let mut proposals: Vec<_> = all.filter(|proposal| proposal.class == class).collect();
    proposals.sort_unstable_by_key(|proposal| (proposal.hotel_id, proposal.id_a, proposal.id_b));
    proposals
}
