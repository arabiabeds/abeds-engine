//! The search of the retail site.
//!
//! ```text
//! form -> SearchInput ── the agency's chain, the settings ──> View ─┐
//!              └──────> Request -> platform search -> Run (states) ─┴-> Reading -> SearchResult
//!                                                                    └-> Updates -> the events of an open page
//! ```
//!
//! One search of an agent is one search of the platform, made as the agency: its offers are the agency's to quote. It
//! shows its first hotels as soon as the fastest supplier has answered, and a page follows it until it is complete.
//!
//! What is found stays in the memory of this process for half an hour, without prices: see [`run`]. Each answer is
//! priced when somebody reads it: see [`answer`].

mod answer;
mod hotel;
mod input;
mod run;

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hasher as _};
use std::sync::Arc;
use std::time::Duration;

use abeds_auth::retail::{Permission, RetailPrincipal};
use abeds_db::{Result, retail_agencies, spawn};
use abeds_foundation::error::{ApiError, Code};
use abeds_foundation::json;
use abeds_search::fanout::Budget;
use abeds_search::request::Request;
use abeds_search::{Audience, SearchStream, Seeker, TaxLabels};
use abeds_sessionlog::{Meta, Recorder};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::Serialize;
use serde_json::json;
use tokio::time::{Instant, timeout};

use self::answer::Reference;
pub use self::answer::{BedOption, Hotel, Rate, Room};
pub(crate) use self::answer::{Sale, View};
pub use self::hotel::{HotelPage, HotelPolicies, HotelRooms, NearbyPlace, RoomPhotos, UnavailableRoom};
pub(crate) use self::input::Wishes;
pub use self::input::{MapBox, Occupancy, SearchInput};
pub(crate) use self::run::{Owner, Run, Runs, State};
use crate::pricing::Chain;
use crate::settings::Settings;
use crate::{RetailService, refused, require};

/// What a search needs beside its suppliers: finding the place, reading the hotels.
const OVERHEAD: Duration = Duration::from_secs(10);

/// How long a poll waits for something new.
const POLL: Duration = Duration::from_secs(25);

/// How much longer than the search itself somebody waits for its end.
const SLACK: Duration = Duration::from_secs(5);

const SUGGESTIONS: i64 = 10;

/// The result of `GET /destinations`.
#[derive(Debug, Serialize)]
pub struct Destination {
    pub r#type: String,
    pub id: String,
    pub label: String,
    pub sublabel: String,
    pub country_code: String,
}

/// What a reader of a search gets.
pub enum Found {
    Reading(Reading),
    /// Nothing new came while they waited.
    Nothing {
        search_id: String,
        after: u32,
    },
}

/// A search in one state, ready to be priced.
pub struct Reading {
    run: Arc<Run>,
    state: Arc<State>,
    labels: Arc<TaxLabels>,
}

/// Everything an agent sees of a search.
#[derive(Debug, Serialize)]
pub struct SearchResult<'a> {
    pub search_id: &'a str,
    pub revision: u32,
    /// Nothing changes any more.
    pub complete: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub failed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<&'a ApiError>,
    /// A supplier is missing: it has not answered yet, or it failed.
    pub partial: bool,
    pub suppliers_total: usize,
    pub suppliers_answered: usize,
    pub checkin: String,
    pub checkout: String,
    pub nights: u32,
    pub currency: &'a str,
    pub markup_percent: f64,
    /// What the platform understood the destination to be.
    pub destination: String,
    pub total_hotels: usize,
    pub occupancies: &'a [Occupancy],
    pub elapsed_ms: u64,
    pub hotels: Vec<Hotel<'a>>,
}

/// What changed since the state a page was told last.
#[derive(Debug, Serialize)]
struct SearchUpdate<'p, 'a> {
    search_id: &'a str,
    revision: u32,
    complete: bool,
    partial: bool,
    total_hotels: usize,
    suppliers_total: usize,
    suppliers_answered: usize,
    elapsed_ms: u64,
    /// Every hotel of the new state, in its order.
    order: Vec<&'a str>,
    /// The hotels that are new or differ in anything, as a whole.
    hotels: Vec<&'p Hotel<'a>>,
    /// Those that are gone.
    removed: Vec<String>,
}

/// An event for an open page.
pub struct Event {
    pub name: &'static str,
    /// The state it leads to.
    pub revision: u32,
    /// JSON.
    pub data: String,
}

/// The hotels of a state in their order, each with a number that differs when the agent would see a difference.
type Prints = Vec<(String, u64)>;

/// Tells an open page what changes until the search is complete: first everything, then the differences. A page that
/// falls behind gets several changes as one.
pub struct Updates {
    run: Arc<Run>,
    labels: Arc<TaxLabels>,
    /// The state the page has.
    sent: Option<(Arc<State>, Prints)>,
    ends_at: Instant,
}

impl RetailService {
    /// What an agent may mean who has typed `text` so far.
    pub async fn destinations(&self, who: &RetailPrincipal, text: &str) -> Result<Vec<Destination>> {
        require(who, Permission::Search)?;
        let suggestions = abeds_content::suggest(text, SUGGESTIONS).await.map_err(refused)?;
        let destination = |suggestion: abeds_content::Suggestion| Destination {
            r#type: suggestion.r#type,
            id: suggestion.id,
            label: suggestion.label,
            sublabel: suggestion.sublabel,
            country_code: suggestion.country_code,
        };
        Ok(suggestions.into_iter().map(destination).collect())
    }

    /// Starts a search and waits for its first hotels. The search goes on when the agent does not wait that long.
    pub async fn start_search(
        &self,
        who: &RetailPrincipal,
        recorder: Option<Recorder>,
        mut input: SearchInput,
    ) -> Result<Found> {
        require(who, Permission::Search)?;
        let wishes = input.check(&who.user.agency_currency)?;
        let settings = Settings::read().await;
        let agency_id = who.user.agency_id;
        let chain = retail_agencies::chain(agency_id).await;
        let chain = chain.unwrap_or_else(|error| {
            tracing::error!(%error, agency_id, "the agencies above an agency cannot be read");
            Vec::new()
        });
        if chain.is_empty() {
            let message = "pricing is unavailable; check the server logs for details";
            return Err(refused(ApiError::new(Code::Internal, message)));
        }
        let position = if input.is_around_a_hotel() {
            abeds_content::position(&input.property_id).await.ok().flatten()
        } else {
            None
        };

        let now = (self.clock)();
        let today = now.to_zoned_datetime(TimeZone::UTC).date();
        let request = input.draft(position).check(today).map_err(refused)?;
        let view = View {
            chain: Chain::new(&chain, settings.default_markup_percent),
            cancel_buffer: settings.cancel_buffer,
            wishes,
            checkin: request.checkin,
            checkout: request.checkout,
            nights: request.nights,
            currency: input.currency.clone(),
            is_for_one_hotel: input.is_for_one_hotel(),
            reference: position.map(|position| Reference {
                hotel_id: input.property_id.clone(),
                position,
            }),
            party: input.occupancies.clone(),
        };
        let id = format!("rs_{}", hex::encode(rand::random::<[u8; 16]>()));
        if let Some(recorder) = &recorder {
            recorder.summarize(summary(who, &id, &input, &request)).await;
        }
        let longest = settings.longest_stage() + OVERHEAD;
        let run = Arc::new(Run::new(id, Owner::User(who.user.id), now, longest, view));
        self.searches.keep(run.clone(), now);

        let budget = Budget::ladder(settings.search_stages).expect("a setting without a stage counts as not set");
        let seeker = Seeker {
            tenant: who.commerce_tenant(),
            organization_id: Some(who.user.organization_id),
            sees_suppliers: false,
            // The page needs to know which property a hotel's content is from, and never tells the agent.
            audience: Audience::Viewer,
            kept: None,
            image_links: None,
            recorder: recorder.clone(),
        };
        let stream = self.search.stream(seeker, request, now, budget);
        spawn(follow(run.clone(), stream, recorder, self.clock));
        Ok(self.read(run, 0, longest + SLACK).await)
    }

    /// A search of this user, as soon as it is in a later state than `after`. A complete one answers at once: nothing
    /// later comes.
    pub async fn search(&self, who: &RetailPrincipal, id: &str, after: u32) -> Result<Found> {
        let run = self.run_of(who, id)?;
        Ok(self.read(run, after, POLL).await)
    }

    async fn read(&self, run: Arc<Run>, after: u32, patience: Duration) -> Found {
        match run.after(after, patience).await {
            Some(state) => Found::Reading(Reading {
                run,
                state,
                labels: self.search.setup().tax_labels.clone(),
            }),
            None => Found::Nothing {
                search_id: run.id.clone(),
                after,
            },
        }
    }

    /// Follows a search. `None` when the page says it has the last state already, so that it stops asking.
    pub fn updates(&self, who: &RetailPrincipal, id: &str, last_seen: Option<u32>) -> Result<Option<Updates>> {
        let run = self.run_of(who, id)?;
        let is_complete = |state: Arc<State>| state.is_complete && last_seen.is_some_and(|seen| seen >= state.number);
        if run.newest().is_some_and(is_complete) {
            return Ok(None);
        }
        Ok(Some(Updates {
            ends_at: Instant::now() + run.longest + SLACK,
            run,
            labels: self.search.setup().tax_labels.clone(),
            sent: None,
        }))
    }

    /// Frees the memory of the searches nobody can read any more.
    pub fn forget_old_searches(&self) {
        let now = (self.clock)();
        self.searches.forget_old(now);
        self.adopted.forget_old(now);
    }

    fn run_of(&self, who: &RetailPrincipal, id: &str) -> Result<Arc<Run>> {
        let run = self.searches.of_user(id, who.user.id, (self.clock)());
        run.ok_or_else(|| {
            let message = "no such search; it may have expired -- search again";
            refused(ApiError::not_found(message))
        })
    }
}

/// Publishes every state of a search, and a complete one in any case. When the search breaks off after its first
/// hotels, those stay what they are and can be booked.
async fn follow(run: Arc<Run>, mut stream: SearchStream, recorder: Option<Recorder>, clock: fn() -> Timestamp) {
    let started = Instant::now();
    let mut number = 0;
    let publishing = async {
        while let Some(found) = stream.next().await {
            let found = found?;
            if found.is_complete {
                // Leaves its note in the session log. The page it makes is made again for each reader.
                found.outcome.answer().await;
            }
            number += 1;
            run.publish(State {
                number,
                is_complete: found.is_complete,
                is_cut_short: false,
                suppliers_total: found.suppliers_total,
                suppliers_answered: found.suppliers_answered,
                at: clock(),
                elapsed: started.elapsed(),
                found: Ok(found),
            });
        }
        Ok(())
    };
    let ended = timeout(run.longest, publishing).await.unwrap_or_else(|_| {
        let message = "the search was cancelled before it completed";
        Err(ApiError::new(Code::Internal, message))
    });
    if let Some(recorder) = recorder {
        let note = Meta::from_iter([
            ("search_id".to_owned(), json!(run.id)),
            ("revisions".to_owned(), json!(number)),
            ("failed".to_owned(), json!(ended.is_err())),
        ]);
        recorder.note("retail_search", note).await;
    }
    let Err(error) = ended else { return };
    let last = run.newest();
    if last.is_some() {
        tracing::warn!(search_id = run.id, %error, "a search ended early, its last hotels stay");
    }
    run.publish(State {
        number: number + 1,
        is_complete: true,
        is_cut_short: last.is_some(),
        suppliers_total: last.as_ref().map_or(0, |last| last.suppliers_total),
        suppliers_answered: last.as_ref().map_or(0, |last| last.suppliers_answered),
        at: last.as_ref().map_or_else(clock, |last| last.at),
        elapsed: started.elapsed(),
        found: last.map_or(Err(error), |last| last.found.clone()),
    });
}

/// What the list of sessions shows about a search.
fn summary(who: &RetailPrincipal, id: &str, input: &SearchInput, request: &Request) -> Meta {
    let mut summary = session_summary(who);
    let mut add = |name: &str, value| summary.insert(name.to_owned(), value);
    add("search_id", json!(id));
    add("checkin", json!(request.checkin));
    add("checkout", json!(request.checkout));
    add("rooms", json!(request.party.len()));
    let place = [
        ("destination", &input.destination),
        ("region_id", &input.region_id),
        ("property_id", &input.property_id),
    ];
    for (name, value) in place.into_iter().filter(|(_, value)| !value.is_empty()) {
        add(name, json!(value));
    }
    if input.bbox.is_some() {
        add("bbox", json!(true));
        if !input.names_a_place() {
            add("destination", json!("map"));
        }
    }
    summary
}

/// What the list of sessions shows about everything an agent does.
#[must_use]
pub fn session_summary(who: &RetailPrincipal) -> Meta {
    Meta::from_iter([
        ("channel".to_owned(), json!("retail")),
        ("agency_id".to_owned(), json!(who.user.agency_id)),
        ("agency".to_owned(), json!(who.user.agency_name)),
        ("user".to_owned(), json!(who.user.email)),
    ])
}

impl Reading {
    #[must_use]
    pub fn result(&self) -> SearchResult<'_> {
        result(&self.run, &self.state, &self.labels)
    }
}

fn result<'a>(run: &'a Run, state: &'a State, labels: &'a TaxLabels) -> SearchResult<'a> {
    let View {
        wishes,
        checkin,
        checkout,
        nights,
        currency,
        party,
        ..
    } = &run.view;
    let page = state.outcome().map(abeds_search::Outcome::page);
    let hotels = page.as_ref();
    let hotels = hotels.map_or_else(Vec::new, |page| run.view.hotels(&page.properties, labels, state.at));
    SearchResult {
        search_id: &run.id,
        revision: state.number,
        complete: state.is_complete,
        failed: page.is_none(),
        error: state.found.as_ref().err(),
        partial: state.is_cut_short || page.as_ref().is_some_and(|page| page.partial_results),
        suppliers_total: state.suppliers_total,
        suppliers_answered: state.suppliers_answered,
        checkin: checkin.to_string(),
        checkout: checkout.to_string(),
        nights: page.as_ref().map_or(0, |_| *nights),
        currency,
        markup_percent: wishes.markup_percent,
        destination: page
            .as_ref()
            .map(|page| page.resolved_destination.label.clone())
            .unwrap_or_default(),
        occupancies: party,
        elapsed_ms: state.elapsed.as_millis().try_into().unwrap_or(u64::MAX),
        total_hotels: hotels.len(),
        hotels,
    }
}

impl Updates {
    /// The next event, or `None` when the page has been told everything.
    pub async fn next(&mut self) -> Option<Event> {
        let after = self.sent.as_ref().map_or(0, |(state, _)| state.number);
        if self.sent.as_ref().is_some_and(|(state, _)| state.is_complete) {
            return None;
        }
        let patience = self.ends_at.saturating_duration_since(Instant::now());
        let state = self.run.after(after, patience).await?;
        let result = result(&self.run, &state, &self.labels);
        let prints = result
            .hotels
            .iter()
            .map(|hotel| (hotel.property_id.to_owned(), print(hotel)));
        let prints: Prints = prints.collect();
        let (name, data) = match &self.sent {
            None => ("snapshot", json::to_vec(&result)),
            Some((_, before)) => ("update", json::to_vec(&update(&result, before, &prints))),
        };
        let data = data.expect("a search is plain data");
        let event = Event {
            name,
            revision: state.number,
            data: String::from_utf8(data).expect("JSON is UTF-8"),
        };
        self.sent = Some((state, prints));
        Some(event)
    }
}

/// `before` is what the page has, and `now` belongs to `result`.
fn update<'p, 'a>(
    result: &'p SearchResult<'a>,
    before: &[(String, u64)],
    now: &[(String, u64)],
) -> SearchUpdate<'p, 'a> {
    let had: HashMap<&str, u64> = before.iter().map(|(id, print)| (&**id, *print)).collect();
    let order: Vec<&str> = result.hotels.iter().map(|hotel| hotel.property_id).collect();
    let is_changed = |(id, print): &(String, u64)| had.get(&**id) != Some(print);
    let changed = result.hotels.iter().zip(now).filter(|(_, now)| is_changed(now));
    let gone = before.iter().filter(|(id, _)| !order.contains(&&**id));
    SearchUpdate {
        search_id: result.search_id,
        revision: result.revision,
        complete: result.complete,
        partial: result.partial,
        total_hotels: result.total_hotels,
        suppliers_total: result.suppliers_total,
        suppliers_answered: result.suppliers_answered,
        elapsed_ms: result.elapsed_ms,
        hotels: changed.map(|(hotel, _)| hotel).collect(),
        removed: gone.map(|(id, _)| id.clone()).collect(),
        order,
    }
}

fn print(hotel: &Hotel) -> u64 {
    let mut hasher = DefaultHasher::new();
    hasher.write(&json::to_vec(hotel).expect("a hotel is plain data"));
    hasher.finish()
}

#[cfg(test)]
mod tests;
