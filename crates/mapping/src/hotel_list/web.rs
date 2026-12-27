//! A third fact for the hotels that are not settled: what a hotel says about itself on the web.
//!
//! The algorithm and the agent both go by a name and a position. Where they disagree, more thinking about the same two facts
//! settles nothing. So an agent looks up the phone number, the street and the district of the hotel, and holds them against
//! ours. What it finds is evidence and no opinion, and does not go into the formula of [`decision`](super::decision):
//!
//! ```text
//! confirmed          96 when the number is the one that we have, otherwise 92, unless the hotel has more already
//! refuted, absent    the hotel goes. It was a weak guess, and now it is a wrong one
//! unclear            nothing changes
//! ```
//!
//! Conflicts are asked about first. In a trial with 180 hotels the web refuted 29 of 48 conflicts, but only 4 of the 128
//! where both had agreed. It never finds a hotel that nobody has thought of.
//!
//! Every hotel costs a search, and not every search may be used for this. `scripts/hotel-list/README.md` says which.

use std::collections::BTreeMap;

use abeds_matching::Phone;
use serde::{Deserialize, Serialize};

use super::decision::{Decided, Verdict};
use super::packets::{Packets, Prompt, line, place};
use super::shortlist::Choice;

/// Each hotel takes at least one search, so an agent gets few of them.
pub(super) const PACKETS: Packets = Packets {
    folder: "web",
    name: "batch",
    size: 45,
    prompt: Prompt {
        file: "web-arbitration.md",
        text: include_str!("../../prompts/web-arbitration.md"),
    },
};

const BY_NUMBER: u8 = 96;
const BY_ADDRESS: u8 = 92;

/// What an agent has found out about a hotel.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Finding {
    pub verdict: Evidence,
    /// The hotel of ours that it is about.
    pub hotel_id: Option<String>,
    pub phone: Option<String>,
    pub district: Option<String>,
    pub address: Option<String>,
    pub source: Option<String>,
    pub note: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Evidence {
    Confirmed,
    Refuted,
    /// The hotel in the list exists, and it is another one than ours.
    Absent,
    Unclear,
}

impl Finding {
    /// The steps can have run again since, and then the hotel can be another one. A finding says nothing about that one.
    fn is_about(&self, chosen: &Choice) -> bool {
        self.hotel_id.as_deref() == Some(chosen.hotel.hotel_id.as_str())
    }

    fn has_number_of(&self, chosen: &Choice) -> bool {
        let found = Phone::new(self.phone.as_deref().unwrap_or_default());
        Phone::new(&chosen.hotel.phone).matches(&found)
    }
}

/// A question for each hotel below the ceiling that nobody has looked up. The least certain ones come first.
pub(super) fn questions(decided: &[Decided], findings: &BTreeMap<String, Finding>, ceiling: u8) -> Vec<String> {
    let mut open = Vec::from_iter(decided.iter().filter_map(|hotel| {
        let chosen = hotel.decision.chosen.as_ref()?;
        let finding = findings.get(&hotel.matched.listed.external_id);
        let is_known = finding.is_some_and(|finding| finding.is_about(chosen));
        (hotel.decision.confidence < ceiling && !is_known).then_some((hotel, chosen))
    }));
    open.sort_by_key(|(hotel, _)| (hotel.decision.agreement, hotel.decision.confidence));
    open.into_iter()
        .map(|(hotel, chosen)| question(hotel, chosen))
        .collect()
}

fn question(hotel: &Decided, chosen: &Choice) -> String {
    let (listed, decision, ours) = (&hotel.matched.listed, &hotel.decision, &chosen.hotel);
    format!(
        "### {}\nSUPPLIER  : {}   {}\nCANDIDATE : {}\n            hotel_id={} | city={} | address={} | postcode={} | \
         phone={} | type={}\nCURRENT   : confidence={} agreement={}\n\n",
        listed.external_id,
        line(&listed.name),
        place(listed),
        line(&ours.name),
        ours.hotel_id,
        line(&ours.city),
        line(&ours.address),
        line(&ours.postal_code),
        line(&ours.phone),
        line(&ours.category),
        decision.confidence,
        super::Word(decision.agreement),
    )
}

/// Changes the decisions by what was found, and says how many findings had no hotel to say anything about.
pub(super) fn apply(decided: &mut [Decided], findings: &BTreeMap<String, Finding>, accept: u8) -> usize {
    let mut unused = 0;
    for hotel in decided {
        let Some(finding) = findings.get(&hotel.matched.listed.external_id) else {
            continue;
        };
        let decision = &mut hotel.decision;
        let Some(chosen) = decision.chosen.as_ref().filter(|chosen| finding.is_about(chosen)) else {
            unused += 1;
            continue;
        };
        let refusal = match finding.verdict {
            Evidence::Confirmed => {
                let least = if finding.has_number_of(chosen) {
                    BY_NUMBER
                } else {
                    BY_ADDRESS
                };
                decision.confidence = decision.confidence.max(least);
                if decision.confidence >= accept {
                    decision.verdict = Verdict::AutoAccept;
                }
                None
            }
            Evidence::Refuted => Some("web evidence refuted the match"),
            Evidence::Absent => Some("web evidence identified a different hotel; ours may be absent"),
            Evidence::Unclear => None,
        };
        if let Some(refusal) = refusal {
            decision.chosen = None;
            decision.confidence = 0;
            decision.verdict = Verdict::NoMatch;
            decision.notes.push(refusal.to_owned());
        }
        hotel.web = Some(finding.clone());
    }
    unused
}

#[cfg(test)]
mod tests {
    use super::super::decision::{Agreement, decide};
    use super::super::settings::Thresholds;
    use super::super::shortlist::Matched;
    use super::*;

    /// A hotel that is `H<id>`, by an agreement and a confidence.
    fn decided(id: &str, agreement: Agreement, confidence: u8) -> Decided {
        let mut choice = Choice {
            score: 0.9,
            ..Choice::default()
        };
        choice.hotel.hotel_id = format!("H{id}");
        choice.hotel.phone = "+90 232 898 31 31".to_owned();
        let mut matched = Matched {
            choices: vec![choice],
            ..Matched::default()
        };
        matched.listed.external_id = id.to_owned();
        let mut decision = decide(&matched, None, None, &Thresholds::default());
        (decision.agreement, decision.confidence) = (agreement, confidence);
        Decided {
            matched,
            decision,
            web: None,
        }
    }

    fn findings(text: &str) -> BTreeMap<String, Finding> {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn the_least_certain_hotel_is_looked_up_first() {
        let decided = [
            decided("1", Agreement::Agree, 80),
            decided("2", Agreement::AlgoOnly, 70),
            decided("3", Agreement::Conflict, 62),
            decided("4", Agreement::Conflict, 58),
            decided("5", Agreement::Agree, 90),
            decided("6", Agreement::LlmOnly, 70),
        ];
        // The web did not know hotel 4. Asking again would not change that. Hotel 6 was another one when it was looked up.
        let known = findings(
            r#"{"4": {"verdict": "unclear", "hotel_id": "H4"}, "6": {"verdict": "refuted", "hotel_id": "H9"}}"#,
        );
        let questions = questions(&decided, &known, 90);
        let ids = Vec::from_iter(questions.iter().map(|question| &question[4..5]));
        assert_eq!(ids, ["3", "6", "2", "1"]);
        assert!(
            questions[0].contains("hotel_id=H3 | city=- | address=- | postcode=- | phone=+90 232 898 31 31 | type=-")
        );
        assert!(questions[0].ends_with("CURRENT   : confidence=62 agreement=conflict\n\n"));
    }

    #[test]
    fn evidence_settles_a_hotel_either_way() {
        let mut decided = Vec::from_iter(["1", "2", "3", "4", "5", "6"].map(|id| decided(id, Agreement::Conflict, 60)));
        let findings = findings(
            r#"{"1": {"verdict": "confirmed", "hotel_id": "H1", "phone": "0232 898 3131"},
                "2": {"verdict": "confirmed", "hotel_id": "H2", "phone": "0232 898 3132", "district": null},
                "3": {"verdict": "refuted", "hotel_id": "H3"},
                "4": {"verdict": "unclear", "hotel_id": "H4"},
                "5": {"verdict": "absent", "hotel_id": "H1"},
                "6": {"verdict": "absent"}}"#,
        );
        assert_eq!(apply(&mut decided, &findings, 85), 2);
        let results = Vec::from_iter(
            decided
                .iter()
                .map(|hotel| (hotel.decision.confidence, hotel.decision.verdict)),
        );
        let same = (60, Verdict::Review);
        let (accepted, gone) = (Verdict::AutoAccept, (0, Verdict::NoMatch));
        assert_eq!(results, [(96, accepted), (92, accepted), gone, same, same, same]);
        assert!(decided[2].decision.chosen.is_none() && decided[5].web.is_none());
        assert_eq!(
            decided[2].decision.notes.last().unwrap(),
            "web evidence refuted the match"
        );

        let misspelt = serde_json::from_str::<Finding>(r#"{"verdict": "confirm"}"#).unwrap_err();
        assert!(misspelt.to_string().starts_with("unknown variant `confirm`"));
    }
}
