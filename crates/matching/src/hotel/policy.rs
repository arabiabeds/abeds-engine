//! Which pairs of hotels a run merges without asking anybody.
//!
//! A merge cannot be undone, so a high score is not enough for it: nothing that either hotel holds may contradict the pair,
//! and each of the two has to be clearly the best that the other one could be. Everything else waits for an operator.

use super::evidence::EvidenceClass;
use super::proposal::{MEMBER_VETO, MUTUAL_BEST};

#[derive(Clone, Debug, Default)]
pub struct HotelPolicy {
    /// The score from which on a pair is merged. `None` merges nothing.
    pub merge_from: Option<f64>,
    /// Merges only the pairs that one of these decided about. Empty for all.
    pub classes: Vec<EvidenceClass>,
}

/// Why a pair waits for an operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    /// The score is too low.
    Below,
    /// Something decided about it that the policy does not trust.
    Class,
    /// Two members of the hotels cannot be the same one.
    MemberVeto,
    /// The two are not clearly each other's best.
    NotMutual,
}

impl Hold {
    /// The name in the file of a dry run.
    pub fn label(self) -> &'static str {
        match self {
            Self::Below => "below",
            Self::Class => "class",
            Self::MemberVeto => "member_veto",
            Self::NotMutual => "not_mutual",
        }
    }
}

impl HotelPolicy {
    /// `None` for a pair that is merged. It reads the stored signals, so a pair that has been waiting in the queue is
    /// judged like one that was found just now.
    pub fn hold(&self, score: f64, signals: &[impl AsRef<str>]) -> Option<Hold> {
        let is_mutual = carries(signals, MUTUAL_BEST);
        self.hold_even_if_mutual(score, signals)
            .or((!is_mutual).then_some(Hold::NotMutual))
    }

    /// The same before anybody knows whether the two are each other's best. To find that out takes a lookup.
    pub fn hold_even_if_mutual(&self, score: f64, signals: &[impl AsRef<str>]) -> Option<Hold> {
        if !self.merge_from.is_some_and(|lowest| score >= lowest) {
            Some(Hold::Below)
        } else if !self.classes.is_empty() && !self.classes.contains(&EvidenceClass::of(signals)) {
            Some(Hold::Class)
        } else if carries(signals, MEMBER_VETO) {
            Some(Hold::MemberVeto)
        } else {
            None
        }
    }
}

fn carries(signals: &[impl AsRef<str>], label: &str) -> bool {
    signals.iter().any(|signal| signal.as_ref() == label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_mutual_best_without_a_contradiction_is_merged() {
        let policy = HotelPolicy {
            merge_from: Some(0.95),
            ..HotelPolicy::default()
        };
        assert_eq!(policy.hold(0.95, &["giata", "mutual_best"]), None);
        assert_eq!(policy.hold(0.94999, &["giata", "mutual_best"]), Some(Hold::Below));
        assert_eq!(policy.hold(1.0, &["giata"]), Some(Hold::NotMutual));
        assert_eq!(policy.hold_even_if_mutual(1.0, &["giata"]), None);
        assert_eq!(
            policy.hold(1.0, &["giata", "member_veto", "mutual_best"]),
            Some(Hold::MemberVeto)
        );
        assert_eq!(HotelPolicy::default().hold(1.0, &["mutual_best"]), Some(Hold::Below));
    }

    #[test]
    fn a_policy_can_trust_some_evidence_only() {
        let policy = HotelPolicy {
            merge_from: Some(0.95),
            classes: vec![EvidenceClass::parse("source_ref").unwrap()],
        };
        assert_eq!(policy.hold(1.0, &["mutual_best", "source_ref"]), None);
        assert_eq!(policy.hold(1.0, &["giata", "mutual_best"]), Some(Hold::Class));
    }
}
