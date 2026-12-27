//! The searches that are kept so that a portal user can page, sort and filter without asking the
//! suppliers again.
//!
//! ```text
//! first search:  suppliers -> Answers -> page
//!                                └────── Runs::hold -> the run's id, in the answer
//! next request with that id:  Runs::find -> Answers -> page
//! ```
//!
//! A run is found only by its owner and only for the same search. [`Identity`] is everything that
//! decides which hotels and offers a search finds; what only chooses among them (filters, order,
//! page) may differ. Whatever does not match is a new search, never an error.
//!
//! What a run keeps is up to its caller, because this crate does not know the destination a search
//! was resolved to. Built hotels do not belong there: they take many times the space of the offers.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use abeds_foundation::json::rfc3339;
use abeds_supplier::RoomOccupancy;
use jiff::civil::Date;
use jiff::{SignedDuration, Timestamp};
use serde::Serialize;

use crate::Text;
use crate::request::{Around, Filters, Request, Viewport};

/// Counted from the search and not from the last use: prices get old no matter how often they are
/// looked at. Shorter than the 15 minutes an offer can be quoted, so that an offer on a page can
/// still be booked.
const LIFETIME: SignedDuration = SignedDuration::from_mins(10);

const MAX_RUNS: usize = 64;

/// A user with a few tabs open does not push out everybody else.
const MAX_RUNS_PER_OWNER: usize = 4;

/// The kept searches of one process.
pub struct Runs<T> {
    /// How many offers they hold together at most. Their number alone does not limit the memory: a search of a big city
    /// holds a hundred times what one of a small town does.
    max_offers: usize,
    /// In the order in which they were held, the oldest first.
    held: Mutex<Vec<Held<T>>>,
}

struct Held<T> {
    id: String,
    owner: String,
    identity: Identity,
    narrowing: Option<Narrowing>,
    priced_at: Timestamp,
    offers: usize,
    found: Arc<T>,
}

impl<T> Held<T> {
    fn expires_at(&self) -> Timestamp {
        self.priced_at.saturating_add(LIFETIME).unwrap_or(Timestamp::MAX)
    }

    fn describe(&self, reused: bool) -> Run {
        Run {
            id: self.id.clone(),
            priced_at: rfc3339(self.priced_at),
            expires_at: rfc3339(self.expires_at()),
            reused,
        }
    }
}

/// What an answer says about its run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Run {
    pub id: String,
    pub priced_at: String,
    pub expires_at: String,
    /// Whether this answer came from a kept search.
    pub reused: bool,
}

/// Who searches, as far as it decides what is found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Caller {
    /// Whose settings the search uses. An operator who searches as a client has the client's here.
    pub tenant: String,
    pub organization_id: i64,
    pub sees_suppliers: bool,
    pub point_of_sale: String,
    /// How many hotels the search looks at.
    pub candidate_cap: usize,
    /// The suppliers the tenant is limited to. `None` is no limit and an empty list allows nobody.
    pub allowed_suppliers: Option<Vec<String>>,
}

/// Everything that decides which hotels and offers a search finds.
#[derive(Clone, Debug, PartialEq)]
pub struct Identity {
    caller: Caller,
    property_ids: Vec<String>,
    around: Option<Around>,
    viewport: Option<Viewport>,
    region_id: String,
    destination: String,
    checkin: Date,
    checkout: Date,
    party: Vec<RoomOccupancy>,
    currency: Text,
    nationality: String,
    best_rate_only: bool,
}

impl Identity {
    pub fn new(caller: Caller, request: &Request) -> Self {
        // Every field is named, so a new one cannot be forgotten: it is part of the identity or it
        // stands below with the ones that are not.
        let Request {
            checkin,
            checkout,
            party,
            currency,
            nationality,
            property_ids,
            around,
            viewport,
            region_id,
            destination,
            best_rate_only,
            nights: _,
            filters: _,
            sort: _,
            limit: _,
            offset: _,
        } = request;
        Self {
            caller,
            property_ids: property_ids.clone(),
            around: *around,
            viewport: *viewport,
            region_id: region_id.clone(),
            destination: destination.clone(),
            checkin: *checkin,
            checkout: *checkout,
            party: party.clone(),
            currency: currency.clone(),
            nationality: nationality.clone(),
            best_rate_only: *best_rate_only,
        }
    }
}

/// The filters that already took part in choosing the hotels. Some destinations are found by such a
/// query, and their run holds only the hotels that passed it: another star or city needs a new
/// search.
#[derive(Clone, Debug, PartialEq)]
pub struct Narrowing {
    star_min: Option<f64>,
    star_max: Option<f64>,
    country_code: String,
    city: String,
    name_contains: String,
}

impl Narrowing {
    pub fn of(filters: &Filters) -> Self {
        Self {
            star_min: filters.star_min,
            star_max: filters.star_max,
            country_code: filters.country_code.clone(),
            city: filters.city.clone(),
            name_contains: filters.name_contains.clone(),
        }
    }
}

impl<T> Runs<T> {
    pub fn new(max_offers: usize) -> Self {
        Self {
            max_offers,
            held: Mutex::default(),
        }
    }

    /// Keeps a search that was priced `now` and found so many `offers`. The owner's oldest run makes room for it, or
    /// else the oldest of all.
    ///
    /// `narrowing` is set when the hotels were chosen with the request's filters.
    pub fn hold(
        &self,
        owner: &str,
        identity: Identity,
        narrowing: Option<Narrowing>,
        found: Arc<T>,
        offers: usize,
        now: Timestamp,
    ) -> Run {
        let run = Held {
            id: new_id(),
            owner: owner.to_owned(),
            identity,
            narrowing,
            priced_at: now,
            offers,
            found,
        };
        let described = run.describe(false);
        let mut held = self.unexpired(now);
        let own: Vec<usize> = (0..held.len()).filter(|&at| held[at].owner == owner).collect();
        if own.len() >= MAX_RUNS_PER_OWNER {
            held.remove(own[0]);
        }
        if held.len() >= MAX_RUNS {
            held.remove(0);
        }
        // The new one stays, however big it is.
        while !held.is_empty() && held.iter().map(|run| run.offers).sum::<usize>() + offers > self.max_offers {
            held.remove(0);
        }
        held.push(run);
        described
    }

    /// The owner's run with this id, when it was the same search and still holds every hotel the
    /// request can ask for.
    pub fn find(
        &self,
        id: &str,
        owner: &str,
        identity: &Identity,
        filters: &Filters,
        now: Timestamp,
    ) -> Option<(Run, Arc<T>)> {
        let held = self.unexpired(now);
        let run = held.iter().find(|run| run.id == id)?;
        let narrowing = run.narrowing.as_ref();
        let is_same = run.owner == owner
            && run.identity == *identity
            && narrowing.is_none_or(|narrowing| *narrowing == Narrowing::of(filters));
        is_same.then(|| (run.describe(true), run.found.clone()))
    }

    /// Frees what the runs that are over held. Without it the last ones would stay until somebody searches again.
    pub fn forget_old(&self, now: Timestamp) {
        drop(self.unexpired(now));
    }

    /// Nothing removes a run at the moment it expires; the next access does.
    fn unexpired(&self, now: Timestamp) -> MutexGuard<'_, Vec<Held<T>>> {
        // A panic elsewhere leaves the list whole, because every change to it is one call.
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        held.retain(|run| now < run.expires_at());
        held
    }
}

/// 128 random bits. The owner is checked too, so a guessed id opens nothing.
fn new_id() -> String {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).expect("the system has random numbers");
    format!("{:032x}", u128::from_be_bytes(bytes))
}
