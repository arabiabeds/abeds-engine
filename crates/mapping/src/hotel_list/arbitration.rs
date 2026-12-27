//! The second opinion: an agent reads the names as a person would.
//!
//! It never learns what the algorithm thinks. Whoever knows agrees too easily, and that two agree is worth something only
//! while neither knows of the other. So a question holds what a person would look at, which is the name, the town, the
//! distance, the stars and the address, and no score.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use super::packets::{Packets, Prompt, line, place};
use super::shortlist::{Choice, Matched};

/// 250 hotels are enough to make up for reading the instructions, and few enough that the agent does not begin to skim. When
/// one packet is lost, little is.
pub(super) const PACKETS: Packets = Packets {
    folder: "arbitration",
    name: "chunk",
    size: 250,
    prompt: Prompt {
        file: "llm-arbitration.md",
        text: include_str!("../../prompts/llm-arbitration.md"),
    },
};

/// What the agent says about a hotel.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Answer {
    /// One of the hotels in the question, or none of them. An answer that does not say is a mistake.
    #[serde(deserialize_with = "Option::deserialize")]
    pub hotel_id: Option<String>,
    /// How sure it is of its answer, from 0 to 100. "None of them" can be a sure answer as well.
    #[serde(default)]
    pub confidence: f64,
    #[serde(default)]
    pub reason: String,
}

impl Answer {
    /// Whether it still answers the question. One about a hotel that is no longer among the choices does not.
    fn fits(&self, hotel: &Matched) -> bool {
        self.hotel_id.as_deref().is_none_or(|id| hotel.choice(id).is_some())
    }
}

/// A question for each hotel that needs a second opinion and has none. Where an id has settled what a hotel is, there is
/// nothing to ask.
pub(super) fn questions(matched: &[Matched], answers: &BTreeMap<String, Answer>) -> Vec<String> {
    let is_open = |hotel: &&Matched| {
        let answer = answers.get(&hotel.listed.external_id);
        !hotel.choices.is_empty() && hotel.known.is_none() && !answer.is_some_and(|answer| answer.fits(hotel))
    };
    matched.iter().filter(is_open).map(question).collect()
}

fn question(hotel: &Matched) -> String {
    let listed = &hotel.listed;
    let mut question = format!("#{} | {} | {}\n", listed.external_id, line(&listed.name), place(listed));
    for Choice { hotel, distance_m, .. } in &hotel.choices {
        let mut town = hotel.city.clone();
        if !town.is_empty() && !hotel.country_code.is_empty() {
            town.push_str(", ");
        }
        town.push_str(&hotel.country_code);
        // An empty place would read like a zero, and the instructions say what the sign means.
        let distance = distance_m.map_or("?".to_owned(), |metres| format!("{metres}m"));
        let stars = if hotel.star_rating > 0.0 {
            format!("{}*", hotel.star_rating)
        } else {
            "-".to_owned()
        };
        let (id, name, town, address) = (&hotel.hotel_id, line(&hotel.name), line(&town), line(&hotel.address));
        let _ = writeln!(question, "   {id}: {name} | {town} | {distance} | {stars} | {address}");
    }
    question.push('\n');
    question
}

#[cfg(test)]
mod tests {
    use abeds_db::market::MarketHotel;

    use super::super::file::Listed;
    use super::*;

    fn hotel(id: &str, choices: &[&str]) -> Matched {
        let choices = choices.iter().map(|choice| Choice {
            hotel: MarketHotel {
                hotel_id: choice.to_string(),
                name: "Güllü\nKonakları".to_owned(),
                city: "Selçuk".to_owned(),
                country_code: "TR".to_owned(),
                star_rating: 4.5,
                ..MarketHotel::default()
            },
            distance_m: (*choice == "H1").then_some(71),
            score: 0.9731,
            ..Choice::default()
        });
        Matched {
            listed: Listed {
                external_id: id.to_owned(),
                name: "Gullu \n Konaklari".to_owned(),
                lat: Some(37.942333),
                lon: Some(27.434544),
                ..Listed::default()
            },
            choices: choices.collect(),
            ..Matched::default()
        }
    }

    #[test]
    fn a_question_does_not_give_the_score_away() {
        let expected = "#162015 | Gullu Konaklari | @37.942333,27.434544\n\
                        \x20  H1: Güllü Konakları | Selçuk, TR | 71m | 4.5* | -\n\
                        \x20  H2: Güllü Konakları | Selçuk, TR | ? | 4.5* | -\n\n";
        assert_eq!(question(&hotel("162015", &["H1", "H2"])), expected);
    }

    #[test]
    fn only_what_is_open_is_asked() -> Result<(), serde_json::Error> {
        let hotels = ["1", "2", "3", "4"].map(|id| hotel(id, &["H1"]));
        let answers = r#"{"1": {"hotel_id": "H1", "confidence": 90}, "2": {"hotel_id": null, "reason": "none"},
                          "3": {"hotel_id": "H9"}}"#;
        let open = questions(&hotels, &serde_json::from_str(answers)?);
        let ids = Vec::from_iter(open.iter().map(|question| &question[..2]));
        assert_eq!(ids, ["#3", "#4"]);
        assert!(questions(&[hotel("5", &[])], &BTreeMap::new()).is_empty());

        let label = serde_json::from_str::<Answer>(r#"{"pick": "c1"}"#).unwrap_err();
        assert!(label.to_string().starts_with("missing field `hotel_id`"));
        Ok(())
    }
}
