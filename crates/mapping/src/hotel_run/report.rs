//! How a pair is written down: beside its proposal, for the operator who decides about it, and as a line in the file of a
//! dry run.
//!
//! Both are read by others and keep the names that the Go service gave them: a page of ours shows the first one, and the
//! tool that measures a run against known hotels reads the second one.

use abeds_db::mapping_proposals::Proposal;
use abeds_matching::{Candidate, Cluster, EvidenceClass, HotelPolicy, HotelProposal, MUTUAL_BEST, Standing};
use serde::Serialize;

/// Why the run believes what it does: how the pair ranks on both sides, and what the members of the two hotels say about
/// each other.
#[derive(Debug, Default, Serialize)]
pub(super) struct Evidence<'a> {
    /// Empty when no leg leads to the pair any more.
    leg: &'a str,
    source_id: &'a str,
    target_id: &'a str,
    /// The run has found the pair. A later look at the queue may not find it any more, and then nothing below is known.
    reached: bool,
    score: f64,
    class: &'static str,

    rank: usize,
    candidates: usize,
    margin: f64,
    #[serde(skip_serializing_if = "is_nothing")]
    runner_up_id: &'a str,
    #[serde(skip_serializing_if = "is_nothing")]
    runner_up_name: &'a str,
    #[serde(skip_serializing_if = "is_nothing")]
    runner_up_score: f64,
    #[serde(skip_serializing_if = "is_nothing")]
    twin_runner_up: bool,

    rev_checked: bool,
    #[serde(skip_serializing_if = "is_nothing")]
    rev_rank: usize,
    #[serde(skip_serializing_if = "is_nothing")]
    rev_candidates: usize,
    #[serde(skip_serializing_if = "is_nothing")]
    rev_score: f64,
    #[serde(skip_serializing_if = "is_nothing")]
    rev_margin: f64,
    #[serde(skip_serializing_if = "is_nothing")]
    rev_runner_up_id: &'a str,
    #[serde(skip_serializing_if = "is_nothing")]
    rev_runner_up_name: &'a str,
    #[serde(skip_serializing_if = "is_nothing")]
    rev_runner_up_score: f64,

    /// Each of the two is clearly the best of the other one.
    mutual: bool,
    /// That was enough to merge them.
    mutual_label: bool,

    /// How many pairs of members there are beside the two that the pair was found by, and how many of them agree.
    secondary: usize,
    corroborated: usize,
    #[serde(skip_serializing_if = "is_nothing")]
    veto: &'static str,
    min_secondary: f64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    members: Vec<MemberCheck<'a>>,
}

/// A property of one hotel beside a property of the other one.
#[derive(Debug, Serialize)]
struct MemberCheck<'a> {
    source_property: &'a str,
    target_property: &'a str,
    source_member: String,
    target_member: String,
    #[serde(skip_serializing_if = "is_nothing")]
    anchor: bool,
    score: f64,
    #[serde(skip_serializing_if = "is_nothing")]
    distance_m: f64,
    located: bool,
    #[serde(skip_serializing_if = "is_nothing")]
    veto: &'static str,
    #[serde(skip_serializing_if = "is_nothing")]
    corroborated: bool,
}

/// What a dry run would have done with a pair.
#[derive(Debug, Serialize)]
pub(super) struct Decision<'a> {
    leg: &'a str,
    source: &'a str,
    target: &'a str,
    score: f64,
    rev_score: f64,
    signals: Vec<&'static str>,
    class: &'static str,
    source_members: Vec<String>,
    target_members: Vec<String>,
    distance_m: f64,
    name: f64,
    rank: usize,
    margin: f64,
    twin_runner_up: bool,
    /// Whether a merge hung on the look back. The rest of what it showed is 0 when none did.
    rev_checked: bool,
    rev_best: bool,
    rev_margin: f64,
    secondary: usize,
    corroborated: usize,
    #[serde(skip_serializing_if = "is_nothing")]
    veto: &'static str,
    min_secondary: f64,
    /// It would have been merged.
    auto: bool,
    /// Why it would not.
    #[serde(skip_serializing_if = "is_nothing")]
    reason: &'static str,
    evidence: Evidence<'a>,
}

fn is_nothing<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

impl<'a> Evidence<'a> {
    pub(super) fn of(pair: &'a HotelProposal, leg: &'a str) -> Self {
        let (standing, back) = (&pair.standing, pair.reverse.as_ref());
        let members = &pair.members;
        Self {
            leg,
            source_id: pair.source.hotel_id(),
            target_id: pair.target.hotel_id(),
            reached: true,
            score: pair.score.total,
            class: EvidenceClass::of(&pair.signals()).label(),
            rank: standing.rank,
            candidates: standing.candidates,
            margin: standing.margin,
            runner_up_id: runner_up(standing).0,
            runner_up_name: runner_up(standing).1,
            runner_up_score: runner_up(standing).2,
            twin_runner_up: standing.twin_follows,
            rev_checked: back.is_some(),
            rev_rank: back.map_or(0, |back| back.rank),
            rev_candidates: back.map_or(0, |back| back.candidates),
            rev_score: back.map_or(0.0, |back| back.score),
            rev_margin: back.map_or(0.0, |back| back.margin),
            rev_runner_up_id: back.map_or("", |back| runner_up(back).0),
            rev_runner_up_name: back.map_or("", |back| runner_up(back).1),
            rev_runner_up_score: back.map_or(0.0, |back| runner_up(back).2),
            mutual: pair.is_mutual(),
            mutual_label: pair.is_mutual_best(),
            secondary: members.others_count(),
            corroborated: members.supports(),
            veto: members.veto().map_or("", |veto| veto.label()),
            min_secondary: members.lowest(),
            members: member_checks(pair),
        }
    }

    /// A pair that waits with these signals, as a later look has found it again. What decides about it stays what it was.
    pub(super) fn again(pair: &'a HotelProposal, leg: &'a str, signals: &[String]) -> Self {
        Self {
            class: EvidenceClass::of(signals).label(),
            mutual_label: signals.iter().any(|signal| signal == MUTUAL_BEST),
            ..Self::of(pair, leg)
        }
    }

    /// A pair that waits and that a later look has not found any more. `hotels` are its two, the source first.
    pub(super) fn lost(leg: &'a str, hotels: (&'a str, &'a str), waiting: &Proposal) -> Self {
        Self {
            leg,
            source_id: hotels.0,
            target_id: hotels.1,
            score: waiting.score,
            class: EvidenceClass::of(&waiting.signals).label(),
            ..Self::default()
        }
    }
}

fn runner_up(standing: &Standing) -> (&str, &str, f64) {
    let runner_up = standing.runner_up.as_ref();
    runner_up.map_or(("", "", 0.0), |other| (&other.hotel_id, &other.name, other.score))
}

fn member_checks(pair: &HotelProposal) -> Vec<MemberCheck<'_>> {
    let sources = Vec::from_iter(pair.source.members());
    let targets = Vec::from_iter(pair.target.members());
    let check = |members: &abeds_matching::MemberPair| {
        let (source, target) = (sources[members.source], targets[members.target]);
        MemberCheck {
            source_property: &source.property_id,
            target_property: &target.property_id,
            source_member: code(source),
            target_member: code(target),
            anchor: members.is_anchor(),
            score: members.score,
            distance_m: members.distance_m.unwrap_or_default(),
            located: members.distance_m.is_some(),
            veto: members.veto.map_or("", |veto| veto.label()),
            corroborated: members.is_support(),
        }
    };
    pair.members.iter().map(check).collect()
}

/// A property by its supplier and the code it has there.
fn code(member: &Candidate) -> String {
    let code = member.external_codes.get(&member.supplier).map_or("", String::as_str);
    format!("{}:{code}", member.supplier)
}

fn codes(hotel: &Cluster) -> Vec<String> {
    let mut codes: Vec<String> = hotel.members().map(code).collect();
    codes.sort_unstable();
    codes
}

impl<'a> Decision<'a> {
    /// `reason` is why the pair would have stayed two. `None` when it would have been merged.
    pub(super) fn of(
        pair: &'a HotelProposal,
        leg: &'a str,
        policy: &HotelPolicy,
        reason: Option<&'static str>,
    ) -> Self {
        let evidence = Evidence::of(pair, leg);
        // The look back was made for every pair, but it had a say only in these.
        let back = pair.reverse.as_ref().filter(|_| pair.hangs_on_reverse(policy));
        let is_best = |standing: &&Standing| standing.rank == 1;
        let is_enough = |standing: &&Standing| policy.merge_from.is_some_and(|lowest| standing.score >= lowest);
        Self {
            leg,
            source: evidence.source_id,
            target: evidence.target_id,
            score: evidence.score,
            rev_score: back.map_or(0.0, |back| back.score),
            signals: pair.signals(),
            class: evidence.class,
            source_members: codes(&pair.source),
            target_members: codes(&pair.target),
            distance_m: pair.score.distance_m.unwrap_or_default(),
            name: pair.score.name,
            rank: evidence.rank,
            margin: if evidence.rank == 1 { evidence.margin } else { 0.0 },
            twin_runner_up: evidence.twin_runner_up,
            rev_checked: back.is_some(),
            rev_best: back.filter(is_best).filter(is_enough).is_some(),
            rev_margin: back.filter(is_best).map_or(0.0, |back| back.margin),
            secondary: evidence.secondary,
            corroborated: evidence.corroborated,
            veto: evidence.veto,
            min_secondary: evidence.min_secondary,
            auto: reason.is_none(),
            reason: reason.unwrap_or_default(),
            evidence,
        }
    }
}
