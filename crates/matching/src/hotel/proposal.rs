//! The pairs of hotels worth deciding on, with everything that speaks for and against them.

use super::candidate::Candidate;
use super::cluster::{Cluster, MemberPairs};
use super::policy::HotelPolicy;
use super::ranking::{Ranking, Standing};
use super::scorer::{Score, Scorer};

// What a run finds out beyond the two properties that the scorer compared. The rows already written carry these names
// among the signals, so they are never changed.
/// One of the two hotels has several properties.
const CLUSTER: &str = "cluster";
const MEMBER_CORROBORATED: &str = "member_corroborated";
pub(super) const MEMBER_VETO: &str = "member_veto";
/// Each of the two is the best that the other one could be, and that made up the mind of the run.
pub const MUTUAL_BEST: &str = "mutual_best";

/// A hotel and everything that the lookup says it could be. No hotel is on it twice.
#[derive(Clone, Debug)]
pub struct Shortlist<'c> {
    pub source: &'c Cluster,
    pub counterparts: Vec<&'c Cluster>,
}

/// Two hotels that may be one. It holds the two itself, so that a run can forget all the others it has looked at.
#[derive(Clone, Debug)]
pub struct HotelProposal {
    pub source: Cluster,
    pub target: Cluster,
    /// The score of the two properties that the pair was found by.
    pub score: Score,
    pub members: MemberPairs,
    /// The target among everything that the source could be.
    pub standing: Standing,
    /// The source among everything that the target could be, scored from that side. `None` until somebody has looked.
    pub reverse: Option<Standing>,
    is_mutual_best: bool,
}

impl<'c> Shortlist<'c> {
    /// The pairs that are worth it by their target and its score, the best first.
    pub fn proposals(&self, scorer: &Scorer<'c>, is_worthwhile: impl Fn(&Cluster, f64) -> bool) -> Vec<HotelProposal> {
        let scored = self.score(scorer);
        let ranking = ranking(&scored);
        let worthwhile = scored
            .into_iter()
            .filter(|(target, score)| is_worthwhile(target, score.total));
        let mut proposals: Vec<HotelProposal> = worthwhile
            .filter_map(|(target, score)| {
                Some(HotelProposal {
                    members: MemberPairs::new(self.source, target, &score, scorer),
                    standing: ranking.standing(target.hotel_id())?,
                    source: self.source.clone(),
                    target: target.clone(),
                    score,
                    reverse: None,
                    is_mutual_best: false,
                })
            })
            .collect();
        proposals.sort_by_key(|proposal| proposal.standing.rank);
        proposals
    }

    /// Everything on the list, the best first.
    pub fn ranking(&self, scorer: &Scorer<'c>) -> Ranking<'c> {
        ranking(&self.score(scorer))
    }

    fn score(&self, scorer: &Scorer<'c>) -> Vec<(&'c Cluster, Score)> {
        let anchors: Vec<&Candidate> = self.counterparts.iter().map(|cluster| &cluster.anchor).collect();
        let scores = scorer.score_all(&self.source.anchor, &anchors);
        let scored = self.counterparts.iter().copied().zip(scores);
        scored
            .filter(|(target, _)| may_pair(&self.source.anchor, &target.anchor))
            .collect()
    }
}

fn ranking<'c>(scored: &[(&'c Cluster, Score)]) -> Ranking<'c> {
    let scored = scored.iter().map(|(cluster, score)| (&cluster.anchor, score.total));
    Ranking::new(scored.collect())
}

/// Two properties of one supplier stay apart even when they look alike. Merging them gains a search nothing, because a
/// supplier is asked about a hotel once, and loses a property that is sold on its own. Two unknown suppliers are not one
/// supplier.
fn may_pair(source: &Candidate, target: &Candidate) -> bool {
    source.hotel_id != target.hotel_id && (source.supplier.is_empty() || source.supplier != target.supplier)
}

impl HotelProposal {
    /// The ids of the two, the lower one first, so that a pair has one key however it was found.
    pub fn ids(&self) -> (&str, &str) {
        let (source, target) = (self.source.hotel_id(), self.target.hotel_id());
        if source <= target {
            (source, target)
        } else {
            (target, source)
        }
    }

    /// The names of everything that was found, as they are stored: in alphabetical order.
    pub fn signals(&self) -> Vec<&'static str> {
        let mut labels: Vec<&str> = self.score.fired.iter().map(|signal| signal.label()).collect();
        if !self.source.is_alone() || !self.target.is_alone() {
            labels.push(CLUSTER);
        }
        if self.members.veto().is_some() {
            labels.push(MEMBER_VETO);
        } else if self.members.supports() > 0 {
            labels.push(MEMBER_CORROBORATED);
        }
        if self.is_mutual_best {
            labels.push(MUTUAL_BEST);
        }
        labels.sort_unstable();
        labels
    }

    /// Whether the pair is merged if its two hotels are each other's best.
    pub fn hangs_on_reverse(&self, policy: &HotelPolicy) -> bool {
        self.standing.is_clearly_best() && policy.hold_even_if_mutual(self.score.total, &self.signals()).is_none()
    }

    /// Takes in how the pair looks from the side of the target. There it has to score high enough as well: what no other
    /// candidate of the source carries may be common around the target.
    pub fn look_back(&mut self, reverse: Standing, policy: &HotelPolicy) {
        let is_enough = policy.merge_from.is_some_and(|lowest| reverse.score >= lowest);
        self.is_mutual_best = self.hangs_on_reverse(policy) && reverse.is_clearly_best() && is_enough;
        self.reverse = Some(reverse);
    }

    /// Whether each of the two is clearly the best that the other one could be, however low the pair scores.
    pub fn is_mutual(&self) -> bool {
        self.standing.is_clearly_best() && self.reverse.as_ref().is_some_and(Standing::is_clearly_best)
    }

    /// Whether that made up the mind of the run.
    pub fn is_mutual_best(&self) -> bool {
        self.is_mutual_best
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geo::Point;

    fn hotel(hotel_id: &str, supplier: &str, name: &str) -> Cluster {
        let anchor = Candidate {
            hotel_id: hotel_id.into(),
            supplier: supplier.into(),
            name: name.into(),
            country_code: "SA".into(),
            position: Point::new(21.4, 39.8),
            ..Candidate::default()
        };
        Cluster {
            anchor,
            others: Vec::new(),
        }
    }

    const POLICY: HotelPolicy = HotelPolicy {
        merge_from: Some(0.95),
        classes: Vec::new(),
    };

    #[test]
    fn a_pair_is_merged_when_each_of_the_two_is_the_best_of_the_other() {
        let source = hotel("H2", "one", "Gulplaj Hotel");
        let (same, other) = (hotel("H1", "two", "Hotel Gulplaj"), hotel("H3", "two", "Sea Resort"));
        let list = Shortlist {
            source: &source,
            counterparts: vec![&other, &same],
        };
        let scorer = Scorer::default();
        let mut proposals = list.proposals(&scorer, |_, _| true);
        let found: Vec<&str> = proposals.iter().map(|pair| pair.target.hotel_id()).collect();
        assert_eq!(found, ["H1", "H3"]);

        let pair = &mut proposals[0];
        assert_eq!(pair.ids(), ("H1", "H2"));
        assert!(pair.hangs_on_reverse(&POLICY) && !pair.is_mutual());
        let back = Shortlist {
            source: &same,
            counterparts: vec![&source],
        };
        pair.look_back(back.ranking(&scorer).standing("H2").unwrap(), &POLICY);
        assert!(pair.is_mutual_best());
        assert_eq!(POLICY.hold(pair.score.total, &pair.signals()), None);
    }

    #[test]
    fn a_pair_that_waits_anyway_can_be_mutual_and_still_waits() {
        let (source, target) = (hotel("H1", "one", "Gulplaj Hotel"), hotel("H2", "two", "Gulplaj"));
        let list = |source, target| Shortlist {
            source,
            counterparts: vec![target],
        };
        let scorer = Scorer::default();
        let mut pair = list(&source, &target).proposals(&scorer, |_, _| true).remove(0);
        let nothing = HotelPolicy::default();
        pair.look_back(
            list(&target, &source).ranking(&scorer).standing("H1").unwrap(),
            &nothing,
        );
        assert!(pair.is_mutual() && !pair.is_mutual_best());
        assert!(!pair.signals().contains(&MUTUAL_BEST));
    }

    #[test]
    fn a_supplier_does_not_list_one_hotel_twice() {
        let source = hotel("H1", "one", "Palm");
        let (itself, sibling, nameless) = (source.clone(), hotel("H2", "one", "Palm"), hotel("H3", "", "Palm"));
        let list = Shortlist {
            source: &source,
            counterparts: vec![&itself, &sibling, &nameless],
        };
        let proposals = list.proposals(&Scorer::default(), |_, _| true);
        let found: Vec<&str> = proposals.iter().map(|pair| pair.target.hotel_id()).collect();
        assert_eq!(found, ["H3"]);
    }
}
