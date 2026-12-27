//! What the opinions about a hotel amount to.
//!
//! ```text
//! code_verified   its id leads to one of ours              99
//! agree           both name the same hotel                 0.45 algorithm + 0.40 agent + 15, at most 99
//! conflict        each names another one                   0.65 of the higher one, at most 70
//! algo_only       the agent names none, or was not asked   0.85 algorithm
//! llm_only        the algorithm is not sure enough         0.80 agent
//! both_none       nobody names one                         0
//! ```
//!
//! Two that agree are worth more than either can reach alone. In a conflict one of them is wrong about this hotel, whichever
//! it is, and the limit of 70 sees to it that somebody looks. A phone number on the open map adds 6, and only where the two
//! agree: in a conflict it would be a third opinion and no evidence.
//!
//! The number says which hotels to trust more. It is no probability. Nobody has counted how many of those with 90 are right.

use serde::{Deserialize, Serialize};

use super::arbitration::Answer;
use super::places::Described;
use super::settings::Thresholds;
use super::shortlist::{Choice, Matched};
use super::web::Finding;

/// How the two opinions compare, in the order in which the web is asked about them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Agreement {
    Conflict,
    LlmOnly,
    AlgoOnly,
    Agree,
    CodeVerified,
    BothNone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Verdict {
    AutoAccept,
    Review,
    NoMatch,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Decision {
    /// The best hotel of the algorithm, unless its score is too low to be an opinion. Where an id leads to one of our
    /// hotels it is that one.
    pub algo: Option<Choice>,
    pub algo_confidence: u8,
    pub llm: Option<Choice>,
    pub llm_confidence: u8,
    pub llm_reason: String,
    /// The hotel that it is.
    #[serde(rename = "final")]
    pub chosen: Option<Choice>,
    pub confidence: u8,
    pub agreement: Agreement,
    pub verdict: Verdict,
    /// What the open map has added.
    pub enrichment: Vec<String>,
    pub notes: Vec<String>,
}

/// A hotel in the list, with what was decided about it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Decided {
    #[serde(flatten)]
    pub matched: Matched,
    pub decision: Decision,
    /// What the web says about the hotel that it is.
    pub web: Option<Finding>,
}

pub(super) fn decide(
    hotel: &Matched,
    answer: Option<&Answer>,
    described: Option<&Described>,
    thresholds: &Thresholds,
) -> Decision {
    let mut enrichment = Vec::new();
    if let Some(alias) = &hotel.alias {
        enrichment.push(format!("alias {alias:?}"));
    }
    if described.is_some_and(|described| !described.phones.is_empty()) {
        enrichment.push("phone from Overture".to_owned());
    }
    let mut notes = Vec::new();
    if hotel.listed.position().is_none() {
        notes.push("coordinate could not be anchored".to_owned());
    }
    if hotel.choices.is_empty() {
        notes.push("no candidate found".to_owned());
    }

    if let Some(known) = &hotel.known {
        let unlisted = || Choice {
            hotel: known.hotel.clone(),
            ..Choice::default()
        };
        let chosen = hotel.choice(&known.hotel.hotel_id).cloned().unwrap_or_else(unlisted);
        notes.push(format!(
            "supplier code matched in {}, {} m from the supplier coordinate",
            known.namespace, known.distance_m
        ));
        return Decision {
            algo: Some(chosen.clone()),
            algo_confidence: 99,
            llm: None,
            llm_confidence: 0,
            llm_reason: String::new(),
            chosen: Some(chosen),
            confidence: 99,
            agreement: Agreement::CodeVerified,
            verdict: Verdict::AutoAccept,
            enrichment,
            notes,
        };
    }

    let best = hotel.choices.first();
    let algo_confidence = best.map_or(0, |best| percent(best.score * 100.0));
    let algo = best.filter(|_| algo_confidence >= thresholds.algo_min);
    let llm = answer.and_then(|answer| Some((answer, hotel.choice(answer.hotel_id.as_deref()?)?)));
    let llm_confidence = llm.map_or(0, |(answer, _)| percent(answer.confidence));
    let llm = llm.map(|(_, choice)| choice);

    let (a, l) = (f64::from(algo_confidence), f64::from(llm_confidence));
    let (agreement, chosen, confidence) = match (algo, llm) {
        (Some(algo), Some(llm)) if algo.hotel.hotel_id == llm.hotel.hotel_id => (
            Agreement::Agree,
            Some(algo),
            percent(0.45 * a + 0.40 * l + 15.0).min(99),
        ),
        (Some(algo), Some(llm)) => {
            let surer = if l > a { llm } else { algo };
            (Agreement::Conflict, Some(surer), percent(a.max(l) * 0.65).min(70))
        }
        (Some(algo), None) => (Agreement::AlgoOnly, Some(algo), percent(a * 0.85)),
        (None, Some(llm)) => (Agreement::LlmOnly, Some(llm), percent(l * 0.80)),
        (None, None) => (Agreement::BothNone, None, 0),
    };
    let mut confidence = confidence;
    if agreement == Agreement::Agree && chosen.is_some_and(|chosen| chosen.has_number) {
        confidence = (confidence + 6).min(99);
        enrichment.push("phone corroborated".to_owned());
    }
    let verdict = match chosen {
        Some(_) if confidence >= thresholds.accept => Verdict::AutoAccept,
        Some(_) if confidence >= thresholds.review => Verdict::Review,
        _ => Verdict::NoMatch,
    };
    if let Some(chosen) = chosen {
        let id = &chosen.hotel.hotel_id;
        if verdict == Verdict::NoMatch {
            notes.push(format!("best guess {id} rejected at {confidence}"));
        } else if !hotel.twins.is_empty() && best.is_some_and(|best| best.hotel.hotel_id == *id) {
            notes.push(format!(
                "possible unmerged twin(s) of the pick: {}",
                hotel.twins.join(", ")
            ));
        }
    }
    Decision {
        algo: algo.cloned(),
        algo_confidence,
        llm: llm.cloned(),
        llm_confidence,
        llm_reason: answer.map(|answer| answer.reason.clone()).unwrap_or_default(),
        chosen: chosen.filter(|_| verdict != Verdict::NoMatch).cloned(),
        confidence,
        agreement,
        verdict,
        enrichment,
        notes,
    }
}

/// A whole number from 0 to 100. A half goes to the even side, as it does in the first version of these formulas, which was
/// written in Python and whose results the thresholds were chosen by.
fn percent(number: f64) -> u8 {
    number.clamp(0.0, 100.0).round_ties_even() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(id: &str, score: f64) -> Choice {
        let mut choice = Choice {
            score,
            ..Choice::default()
        };
        choice.hotel.hotel_id = id.to_owned();
        choice
    }

    fn hotel(choices: Vec<Choice>) -> Matched {
        let mut hotel = Matched {
            choices,
            ..Matched::default()
        };
        (hotel.listed.lat, hotel.listed.lon) = (Some(1.0), Some(1.0));
        hotel
    }

    fn answer(hotel_id: Option<&str>, confidence: f64) -> Answer {
        Answer {
            hotel_id: hotel_id.map(str::to_owned),
            confidence,
            reason: "because".to_owned(),
        }
    }

    fn decided(hotel: &Matched, answer: Option<Answer>) -> Decision {
        decide(hotel, answer.as_ref(), None, &Thresholds::default())
    }

    #[test]
    fn two_opinions_make_one_number() {
        use Agreement::*;
        use Verdict::*;
        let two = || hotel(vec![choice("A", 0.95), choice("B", 0.80)]);
        let one = |score| hotel(vec![choice("A", score)]);
        for (hotel, answer, agreement, confidence, verdict, id) in [
            // 0.45 * 95 + 0.40 * 90 + 15 is 93.75.
            (two(), Some(answer(Some("A"), 90.0)), Agree, 94, AutoAccept, "A"),
            (one(1.0), Some(answer(Some("A"), 100.0)), Agree, 99, AutoAccept, "A"),
            (two(), Some(answer(Some("B"), 99.0)), Conflict, 64, Review, "B"),
            (two(), Some(answer(Some("B"), 40.0)), Conflict, 62, Review, "A"),
            (two(), None, AlgoOnly, 81, Review, "A"),
            (two(), Some(answer(None, 90.0)), AlgoOnly, 81, Review, "A"),
            // An id that nobody has asked about is no opinion.
            (two(), Some(answer(Some("C"), 90.0)), AlgoOnly, 81, Review, "A"),
            (one(0.5), Some(answer(Some("A"), 80.0)), LlmOnly, 64, Review, "A"),
            (one(0.5), Some(answer(Some("A"), 1000.0)), LlmOnly, 80, Review, "A"),
            (one(0.5), Some(answer(None, 90.0)), BothNone, 0, NoMatch, ""),
            (one(0.63), None, AlgoOnly, 54, NoMatch, ""),
        ] {
            let decision = decided(&hotel, answer);
            let chosen = decision.chosen.map_or(String::new(), |chosen| chosen.hotel.hotel_id);
            let found = (
                decision.agreement,
                decision.confidence,
                decision.verdict,
                chosen.as_str(),
            );
            assert_eq!(found, (agreement, confidence, verdict, id));
        }
        assert_eq!(decided(&one(0.63), None).notes, ["best guess A rejected at 54"]);
    }

    #[test]
    fn a_number_helps_only_where_both_agree() {
        let mut numbered = hotel(vec![choice("A", 0.9), choice("B", 0.85)]);
        numbered.choices[0].has_number = true;
        // 0.45 * 90 + 0.40 * 80 + 15 is 87.5, which becomes 88.
        let agreed = decided(&numbered, Some(answer(Some("A"), 80.0)));
        assert_eq!(
            (agreed.confidence, agreed.enrichment),
            (94, vec!["phone corroborated".to_owned()])
        );
        let disputed = decided(&numbered, Some(answer(Some("B"), 80.0)));
        assert_eq!(
            (disputed.agreement, disputed.enrichment),
            (Agreement::Conflict, Vec::new())
        );
    }

    #[test]
    fn an_id_that_leads_to_a_hotel_settles_it() {
        let mut known = hotel(vec![choice("A", 0.99)]);
        known.known = Some(super::super::codes::Known {
            hotel: choice("Z", 0.0).hotel,
            namespace: "expedia_rapid".to_owned(),
            central_hotel_id: "C1".to_owned(),
            central_name: "Zed".to_owned(),
            distance_m: 12,
        });
        let decision = decided(&known, Some(answer(Some("A"), 99.0)));
        assert_eq!((decision.agreement, decision.confidence), (Agreement::CodeVerified, 99));
        assert_eq!(decision.chosen.unwrap().hotel.hotel_id, "Z");
        assert_eq!(
            decision.notes,
            ["supplier code matched in expedia_rapid, 12 m from the supplier coordinate"]
        );
    }
}
