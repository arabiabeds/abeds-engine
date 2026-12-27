//! The running and finished searches of all agents.
//!
//! ```text
//! platform search -> publish -> Run -> whoever waits: the first answer, a poll, an open page
//! ```
//!
//! A search goes on without the request that started it and publishes its state whenever suppliers have answered. It
//! always ends with a complete state, also when it fails.
//!
//! A state holds what was found and no prices, so a finished search costs little more than the offers themselves. Of
//! the older states only those are kept that have an offer the newer ones lack: a supplier that was asked again
//! replaced its first answer, and the agent may have that one on the screen.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use abeds_foundation::error::ApiError;
use abeds_search::{Outcome, TaxLabels, answer};
use jiff::{SignedDuration, Timestamp};
use tokio::sync::watch;
use tokio::time::timeout;

use super::answer::{Sale, View};

/// The state of a search after some answers.
pub(crate) struct State {
    /// Counts from 1.
    pub number: u32,
    /// Nothing comes after this one.
    pub is_complete: bool,
    /// The search ended before its suppliers did.
    pub is_cut_short: bool,
    /// These count calls to suppliers. A failed one has answered too.
    pub suppliers_total: usize,
    pub suppliers_answered: usize,
    /// When the search was in this state. The terms of its rates are those of this moment.
    pub at: Timestamp,
    pub elapsed: Duration,
    /// An error when the search failed before it found anything.
    pub found: Result<Arc<abeds_search::Revision>, ApiError>,
}

impl State {
    /// The one state of a search that ended before it came here.
    pub fn finished(found: Arc<abeds_search::Revision>, at: Timestamp) -> Self {
        Self {
            number: 1,
            is_complete: true,
            is_cut_short: false,
            suppliers_total: found.suppliers_total,
            suppliers_answered: found.suppliers_answered,
            at,
            elapsed: Duration::ZERO,
            found: Ok(found),
        }
    }

    pub fn outcome(&self) -> Option<&Outcome> {
        self.found.as_ref().ok().map(|revision| &revision.outcome)
    }
}

/// Whose search it is. For anybody else it is not there, also when both work for one agency.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Owner {
    User(i64),
    /// An operator who searched as this agency.
    Operator {
        name: String,
        agency_id: i64,
    },
}

/// One search of one agent, or of an operator as an agency.
pub(crate) struct Run {
    pub id: String,
    pub owner: Owner,
    pub started_at: Timestamp,
    /// By then the search has ended, whatever happens.
    pub longest: Duration,
    pub view: View,
    /// The newest one last.
    states: watch::Sender<Vec<Arc<State>>>,
}

impl Run {
    pub fn new(id: String, owner: Owner, started_at: Timestamp, longest: Duration, view: View) -> Self {
        Self {
            id,
            owner,
            started_at,
            longest,
            view,
            states: watch::Sender::new(Vec::new()),
        }
    }

    pub fn publish(&self, state: State) {
        self.states.send_modify(|states| {
            let is_covered = |old: &Arc<State>| match (old.outcome(), state.outcome()) {
                (Some(old), Some(new)) => new.has_all_of(old),
                (None, _) => true,
                (Some(_), None) => false,
            };
            if states.last().is_some_and(is_covered) {
                states.pop();
            }
            states.push(Arc::new(state));
        });
    }

    /// How many offers its states hold. What two of them share counts twice.
    fn offers(&self) -> usize {
        let states = self.states.borrow();
        let outcomes = states.iter().filter_map(|state| state.outcome());
        outcomes.map(Outcome::offers).sum()
    }

    pub fn newest(&self) -> Option<Arc<State>> {
        self.states.borrow().last().cloned()
    }

    /// Every state that is kept, the newest first.
    pub fn states(&self) -> Vec<Arc<State>> {
        self.states.borrow().iter().rev().cloned().collect()
    }

    /// What `read` makes of the rates with these ids, in their order. They are looked for in every state that is kept,
    /// the newest first: the agent may have an older one on the screen. A bed of a rate has an id of its own and is the
    /// same rate.
    pub fn rates<T>(&self, ids: &[String], read: impl Fn(&answer::Hotel, &Sale) -> T) -> Vec<Option<T>> {
        let labels = TaxLabels::default();
        let mut found: Vec<Option<T>> = ids.iter().map(|_| None).collect();
        for state in self.states() {
            if found.iter().all(Option::is_some) {
                break;
            }
            let Some(outcome) = state.outcome() else {
                continue;
            };
            for hotel in &outcome.page().properties {
                for sale in self.view.sales(hotel, &labels, state.at) {
                    let wanted = ids.iter().zip(&mut found);
                    for (_, found) in wanted.filter(|(id, found)| found.is_none() && sale.rate.is_named(id)) {
                        *found = Some(read(hotel, &sale));
                    }
                }
            }
        }
        found
    }

    /// The first state after number `after`, or the complete one, after which none comes. `None` when `patience` ends
    /// before that.
    pub async fn after(&self, after: u32, patience: Duration) -> Option<Arc<State>> {
        let mut states = self.states.subscribe();
        let is_news = |states: &Vec<Arc<State>>| {
            let newest = states.last();
            newest.is_some_and(|state| state.number > after || state.is_complete)
        };
        let states = timeout(patience, states.wait_for(is_news)).await.ok()?.ok()?;
        states.last().cloned()
    }
}

/// The searches that can be read. They are in the memory of this process: a restart forgets them.
pub(crate) struct Runs {
    /// How long a search can be read and booked from.
    lifetime: SignedDuration,
    /// How many there are at most.
    capacity: usize,
    /// How many offers they hold together at most. A search of a big city holds a hundred times what one of a small
    /// town does.
    max_offers: usize,
    runs: Mutex<HashMap<String, Arc<Run>>>,
}

impl Runs {
    pub fn of_agents(max_offers: usize) -> Self {
        Self::new(SignedDuration::from_mins(30), 300, max_offers)
    }

    /// No longer than an offer can be quoted: an operator does not read such a search again.
    pub fn of_operators(max_offers: usize) -> Self {
        Self::new(SignedDuration::from_mins(15), 128, max_offers)
    }

    fn new(lifetime: SignedDuration, capacity: usize, max_offers: usize) -> Self {
        Self {
            lifetime,
            capacity,
            max_offers,
            runs: Mutex::default(),
        }
    }

    /// Keeps a search. When there are too many, or they hold too much, the oldest go. What the new one will find is not
    /// known yet, so it counts from the next one on.
    pub fn keep(&self, run: Arc<Run>, now: Timestamp) {
        let mut runs = self.current(now);
        while runs.len() >= self.capacity || runs.values().map(|run| run.offers()).sum::<usize>() > self.max_offers {
            let oldest = runs.values().min_by_key(|run| run.started_at);
            let Some(oldest) = oldest.map(|run| run.id.clone()) else {
                break;
            };
            runs.remove(&oldest);
        }
        runs.insert(run.id.clone(), run);
    }

    pub fn of(&self, owner: &Owner, id: &str, now: Timestamp) -> Option<Arc<Run>> {
        let runs = self.current(now);
        runs.get(id.trim()).filter(|run| run.owner == *owner).cloned()
    }

    pub fn of_user(&self, id: &str, user_id: i64, now: Timestamp) -> Option<Arc<Run>> {
        self.of(&Owner::User(user_id), id, now)
    }

    /// Frees what the searches that are over held. Without it the last ones would stay until somebody searches
    /// again.
    pub fn forget_old(&self, now: Timestamp) {
        drop(self.current(now));
    }

    fn current(&self, now: Timestamp) -> MutexGuard<'_, HashMap<String, Arc<Run>>> {
        let mut runs = self.runs.lock().unwrap_or_else(PoisonError::into_inner);
        runs.retain(|_, run| now.duration_since(run.started_at) <= self.lifetime);
        runs
    }
}
