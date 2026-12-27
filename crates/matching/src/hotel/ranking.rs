//! What a hotel could be, the likeliest first, and how clearly the first one leads.

use super::candidate::Candidate;
use super::cluster::are_twins;

/// How far the best candidate has to lead over the next one. A smaller lead says that the two look alike, not which of
/// them is right.
const CLEAR_LEAD: f64 = 0.03;

/// The candidates of one hotel with their scores, the best first.
#[derive(Clone, Debug)]
pub struct Ranking<'c>(Vec<(&'c Candidate, f64)>);

/// Where one of the candidates stands among all of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Standing {
    /// 1 is the best one.
    pub rank: usize,
    pub candidates: usize,
    pub score: f64,
    /// How far the best one leads. Of any other one how far it lies behind the best, so it is not above 0.
    pub margin: f64,
    /// What the margin is measured against. `None` when there is nothing else the hotel could be, and the best one leads
    /// by all of its score then.
    pub runner_up: Option<RunnerUp>,
    /// The next one is the best one over again, which its supplier lists twice.
    pub twin_follows: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RunnerUp {
    pub hotel_id: String,
    pub name: String,
    pub score: f64,
}

impl<'c> Ranking<'c> {
    /// Of two with one score the one with the lower id comes first, so that a run over the same hotels comes to the same
    /// result.
    pub fn new(mut candidates: Vec<(&'c Candidate, f64)>) -> Self {
        candidates.sort_by(|(a, x), (b, y)| y.total_cmp(x).then_with(|| a.hotel_id.cmp(&b.hotel_id)));
        Self(candidates)
    }

    /// `None` when the hotel is not among the candidates.
    pub fn standing(&self, hotel_id: &str) -> Option<Standing> {
        let is_it = |(candidate, _): &(&Candidate, f64)| candidate.hotel_id == hotel_id;
        let place = self.0.iter().position(is_it)?;
        let (candidate, score) = self.0[place];
        let is_twin = |(other, _): &(&Candidate, f64)| are_twins(candidate, other);
        let runner_up = match place {
            0 => self.0[1..].iter().find(|other| !is_twin(other)),
            _ => self.0.first(),
        };
        Some(Standing {
            rank: place + 1,
            candidates: self.0.len(),
            score,
            margin: score - runner_up.map_or(0.0, |(_, score)| *score),
            runner_up: runner_up.map(|(other, score)| RunnerUp {
                hotel_id: other.hotel_id.clone(),
                name: other.name.clone(),
                score: *score,
            }),
            twin_follows: place == 0 && self.0.get(1).is_some_and(is_twin),
        })
    }
}

impl Standing {
    pub fn is_clearly_best(&self) -> bool {
        self.rank == 1 && self.margin >= CLEAR_LEAD
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geo::Point;

    fn hotel(hotel_id: &str, name: &str) -> Candidate {
        Candidate {
            hotel_id: hotel_id.into(),
            supplier: "one".into(),
            name: name.into(),
            position: Point::new(21.4, 39.8),
            ..Candidate::default()
        }
    }

    fn behind(standing: &Standing) -> &str {
        &standing.runner_up.as_ref().unwrap().hotel_id
    }

    #[test]
    fn the_best_one_leads_and_the_others_lie_behind_it() {
        let (palm, sea, sun) = (hotel("p", "Palm"), hotel("s", "Sea"), hotel("t", "Sun"));
        let ranking = Ranking::new(vec![(&sea, 0.5), (&sun, 0.5), (&palm, 0.75)]);
        let standing = |id| ranking.standing(id).unwrap();

        let best = standing("p");
        assert_eq!((best.rank, best.candidates, best.margin), (1, 3, 0.25));
        assert!(best.is_clearly_best() && behind(&best) == "s");

        let last = standing("t");
        assert_eq!((last.rank, last.margin, behind(&last)), (3, -0.25, "p"));
        assert_eq!(ranking.standing("nobody"), None);
    }

    #[test]
    fn a_twin_is_no_rival() {
        let (palm, twin, sea) = (hotel("p", "Palm"), hotel("q", "Palm"), hotel("s", "Sea"));
        let ranking = Ranking::new(vec![(&twin, 0.9), (&palm, 0.9), (&sea, 0.4)]);
        let best = ranking.standing("p").unwrap();
        assert!(best.twin_follows && best.is_clearly_best());
        assert_eq!((best.margin, behind(&best)), (0.5, "s"));
        // Only one of the two is the best one, or both would be merged into the same hotel.
        assert!(!ranking.standing("q").unwrap().is_clearly_best());
    }

    #[test]
    fn what_has_no_rival_leads_by_its_score() {
        let palm = hotel("p", "Palm");
        let alone = Ranking::new(vec![(&palm, 0.8)]).standing("p").unwrap();
        assert_eq!((alone.margin, alone.runner_up), (0.8, None));
    }
}
