//! Runs a search from the request to the answer.
//!
//! ```text
//! request -> who may see what -> kept search? ──────────────────────────┐
//!                             -> place -> hotels -> supplier properties │
//!                             -> suppliers -> content of the offers ────┴-> Outcome -> Answer
//! ```
//!
//! [`SearchService::search`] waits for every supplier. [`SearchService::stream`] goes the same way and
//! hands out an outcome whenever there are new offers; its last one is the ordinary answer.
//!
//! A supplier that fails costs its own offers, and the answer says that it is partial. When all fail
//! there is no answer: an outage must not look like a place without free rooms.

use std::num::NonZeroUsize;
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use abeds_db::hotels::{self, Cap, Member};
use abeds_db::{AmenityDictionary, organizations, supplier_access};
use abeds_foundation::error::ApiError;
use abeds_foundation::image_links::ImageLinks;
use abeds_foundation::metrics;
use abeds_sessionlog::{Meta, Recorder};
use hashbrown::HashMap;
use jiff::{SignedDuration, Timestamp};
use serde_json::json;
use tokio::sync::Mutex;
use tokio::time::Instant;

use crate::access::{Access, AccessRules, is_our_own};
use crate::candidate_cache::CandidateCache;
use crate::catalogue::{Candidate, Candidates};
use crate::content::ContentReader;
use crate::fanout::{Asking, Budget, Fanout, Gathered, Question, Reply, milliseconds};
use crate::live::SearchStream;
use crate::outcome::{Outcome, Priced, Timings};
use crate::place::{Finder, Found};
use crate::plan::{self, Plan, plan};
use crate::registry::{LiveOffer, OfferRegistry, RegistryStats, SearchedStay, Seller};
use crate::request::check_checkin;
use crate::run::{Caller, Identity, Run, Runs};
use crate::{Audience, Connections, FxTable, Request, SupplierPriority, TaxLabels, Text, failed};

/// The currency of a search that names none, for a caller whose organization has none either.
const DEFAULT_CURRENCY: &str = "USD";

/// The organization whose suppliers are asked for a platform owner who chose none.
const DEFAULT_ORGANIZATION: i64 = 1;

/// How far paging alone may raise the number of hotels a search looks at. Every one of them costs
/// supplier calls, so a page beyond this is empty and the answer says that there are more hotels.
const MAX_PAGING_REACH: usize = 2000;

/// How a deployment searches.
#[derive(Clone, Debug)]
pub struct Settings {
    /// How many hotels a search looks at; 0 or less for the default of the database layer.
    pub candidate_cap: i64,
    /// How long the hotels of a place are remembered. Zero turns that off.
    pub candidate_lifetime: SignedDuration,
    /// How long a supplier gets.
    pub supplier_timeout: Duration,
    /// How many supplier calls of one search are open at a time.
    pub concurrency: NonZeroUsize,
    /// The shortest time between two pages of a stream.
    pub stream_window: Duration,
    /// How many offers can be quoted at a time, over all searches.
    pub offer_capacity: usize,
    /// How many offers the searches hold that are kept for their next page: the portal's together, and those of the
    /// agencies together.
    pub kept_offers: usize,
}

/// What an operator can change while the program runs. A search takes one of these at its start, so a
/// change does not reach it halfway.
#[derive(Clone, Default)]
pub struct Setup {
    pub connections: Arc<Connections>,
    /// `None` as long as the rules could not be read. Until then only our own staff can search.
    pub access: Option<Arc<AccessRules>>,
    pub fx: Arc<FxTable>,
    pub priority: Arc<SupplierPriority>,
    pub tax_labels: Arc<TaxLabels>,
}

impl Setup {
    /// What a tenant may be served, or `None` as long as nobody knows.
    pub fn access_of(&self, tenant: &str) -> Option<Access> {
        match &self.access {
            Some(rules) => Some(rules.of(tenant)),
            None => is_our_own(tenant).then(Access::default),
        }
    }
}

/// Who searches.
#[derive(Clone)]
pub struct Seeker {
    /// Whose rules count and who may quote the offers. An operator who searches as a client has the
    /// client's here.
    pub tenant: String,
    /// `None` for a platform owner who chose no organization.
    pub organization_id: Option<i64>,
    /// Whoever may not see suppliers cannot filter by them either.
    pub sees_suppliers: bool,
    pub audience: Audience,
    /// Set when the search is kept for the next page.
    pub kept: Option<Kept>,
    /// Set when the answer names images by our own address.
    pub image_links: Option<Arc<ImageLinks>>,
    pub recorder: Option<Recorder>,
}

/// How a portal user's search is kept.
#[derive(Clone, Debug)]
pub struct Kept {
    /// Who may use it again: the user, also while searching as somebody else.
    pub owner: String,
    /// The kept search to answer from, if it is still there and was the same; empty for none.
    pub reuse: String,
}

type Result<T> = std::result::Result<T, ApiError>;

/// Searches, keeps searches, and keeps their offers for a quote. One per process.
pub struct SearchService {
    pub(crate) settings: Settings,
    setup: RwLock<Arc<Setup>>,
    /// Held while the access rules are read, see [`reload_access`](Self::reload_access).
    access_reload: Mutex<()>,
    amenities: Arc<AmenityDictionary>,
    candidates: CandidateCache,
    runs: Runs<Priced>,
    offers: OfferRegistry,
}

/// A search that may start: its defaults are filled in and its caller is known.
pub(crate) struct Query {
    pub request: Arc<Request>,
    seeker: Seeker,
    organization_id: i64,
    access: Access,
    setup: Arc<Setup>,
    cap: Cap,
    /// The moment of the search, for everything but measuring.
    now: Timestamp,
    started: Instant,
}

impl SearchService {
    pub fn new(settings: Settings, setup: Setup) -> Self {
        Self {
            candidates: CandidateCache::new(settings.candidate_lifetime),
            offers: OfferRegistry::new(settings.offer_capacity),
            setup: RwLock::new(Arc::new(setup)),
            access_reload: Mutex::default(),
            amenities: Arc::default(),
            runs: Runs::new(settings.kept_offers),
            settings,
        }
    }

    pub fn setup(&self) -> Arc<Setup> {
        self.setup.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Changes the setup for every search that starts from now on.
    pub fn change(&self, change: impl FnOnce(&mut Setup)) {
        let mut setup = self.setup.write().unwrap_or_else(PoisonError::into_inner);
        change(Arc::make_mut(&mut setup));
    }

    /// Reads again what each tenant may be served. A new agency gets nothing until this has run.
    ///
    /// One at a time: a reading that began before a rule was changed could otherwise end after the one that saw the change,
    /// and bring the old rule back.
    pub async fn reload_access(&self) -> abeds_db::Result<()> {
        let _turn = self.access_reload.lock().await;
        let rules = AccessRules::new(&supplier_access::load().await?);
        self.change(|setup| setup.access = Some(Arc::new(rules)));
        Ok(())
    }

    /// The amenity names this search has read, for whoever else needs them: one set per process is
    /// enough.
    pub fn amenities(&self) -> Arc<AmenityDictionary> {
        self.amenities.clone()
    }

    /// The tenant's offer with this id, as long as it can be quoted.
    pub fn offer(&self, tenant: &str, id: &str, now: Timestamp) -> Option<LiveOffer> {
        self.offers.find(tenant, id, now)
    }

    /// Frees what can be neither read nor quoted any more.
    pub fn forget_old(&self, now: Timestamp) {
        self.runs.forget_old(now);
        self.offers.forget_old(now);
    }

    /// How many offers a list of kept searches may hold.
    pub fn kept_offers(&self) -> usize {
        self.settings.kept_offers
    }

    pub fn offer_stats(&self, now: Timestamp) -> RegistryStats {
        self.offers.stats(now)
    }

    /// Searches and waits for every supplier, or answers from the kept search the seeker names.
    ///
    /// Dropping the future breaks off the supplier calls.
    pub async fn search(&self, seeker: Seeker, request: Request, now: Timestamp) -> Result<Outcome> {
        let query = self.prepare(seeker, request, now).await?;
        let kept = query.seeker.kept.as_ref();
        let kept = kept.map(|kept| (kept.clone(), Identity::new(query.caller(), &query.request)));
        if let Some((kept, identity)) = &kept
            && let Some((run, priced)) = self
                .runs
                .find(&kept.reuse, &kept.owner, identity, &query.request.filters, now)
        {
            query.note_run(&run).await;
            return Ok(query.outcome(priced, Timings::default(), Some(run)));
        }

        let mut running = self.begin(query, &Budget::once(self.settings.supplier_timeout)).await?;
        while let Some(reply) = running.next().await {
            running.take(reply);
        }
        let narrowing = running.place.narrowing.clone();
        let mut outcome = running.finish().await?;
        if let Some((kept, identity)) = kept {
            let (priced, offers) = (outcome.priced.clone(), outcome.offers());
            let run = self.runs.hold(&kept.owner, identity, narrowing, priced, offers, now);
            query_note(outcome.recorder.as_ref(), &run).await;
            outcome.run = Some(run);
        }
        Ok(outcome)
    }

    /// The time a partner's streamed search has: a supplier that can answer in steps is asked for its
    /// first offers early.
    pub fn stream_budget(&self) -> Budget {
        Budget::for_stream(self.settings.supplier_timeout)
    }

    /// Searches and hands out a page whenever there are new offers. It neither keeps the search nor
    /// answers from a kept one.
    pub fn stream(self: &Arc<Self>, seeker: Seeker, request: Request, now: Timestamp, budget: Budget) -> SearchStream {
        SearchStream::start(self.clone(), seeker, request, now, budget)
    }

    pub(crate) async fn prepare(&self, mut seeker: Seeker, mut request: Request, now: Timestamp) -> Result<Query> {
        let started = Instant::now();
        // A kept search belongs to somebody.
        seeker.kept = seeker.kept.filter(|kept| !kept.owner.is_empty());
        if !seeker.sees_suppliers {
            request.filters.suppliers.clear();
        }
        if request.currency.is_empty() {
            request.currency = default_currency(seeker.organization_id).await;
        }
        check_checkin(request.checkin, now)?;

        let setup = self.setup();
        let access = setup.access_of(&seeker.tenant).ok_or_else(|| {
            failed(
                "supplier access rules are unavailable",
                &"they were not read since the start",
            )
        })?;
        Ok(Query {
            cap: cap_for(self.settings.candidate_cap, &request),
            organization_id: seeker.organization_id.unwrap_or(DEFAULT_ORGANIZATION),
            request: Arc::new(request),
            seeker,
            access,
            setup,
            now,
            started,
        })
    }

    /// Finds the hotels and asks the suppliers behind them.
    pub(crate) async fn begin(&self, query: Query, budget: &Budget) -> Result<Running<'_>> {
        let mut finder = Finder {
            request: &query.request,
            cap: query.cap,
            suppliers: query.access.suppliers.as_deref(),
            cache: &self.candidates,
            now: query.now,
            resolving: Duration::ZERO,
            selecting: Duration::ZERO,
        };
        let place = finder.find().await?;
        let mut timings = Timings {
            resolve_ms: milliseconds(finder.resolving),
            candidates_ms: milliseconds(finder.selecting),
            ..Default::default()
        };

        let reading = Instant::now();
        let hotels = place.selected.hotels.clone();
        let members = query.members(&hotels).await?;
        timings.pricing_ms = milliseconds(reading.elapsed());
        let (candidates, plan) = query.plan(hotels, &members);
        for supplier in &plan.not_connected {
            tracing::warn!(supplier, "no connection to a supplier, its hotels are not priced");
        }

        let candidates = Arc::new(candidates);
        // A supplier of another organization is not missing: it was never ours to ask.
        let is_unconnected = plan.jobs.is_empty()
            && !plan.not_connected.is_empty()
            && !members.iter().any(|member| query.is_foreign(member));
        let session_id = match &query.seeker.recorder {
            Some(recorder) => recorder.id().await.to_string(),
            None => String::new(),
        };
        let stay = SearchedStay {
            tenant: query.seeker.tenant.clone(),
            organization_id: query.organization_id,
            session_id,
            checkin: query.request.checkin,
            checkout: query.request.checkout,
            party: query.request.party.clone(),
        };
        let asking = Asking {
            jobs: plan.jobs,
            question: query.question(place.is_one_hotel()),
            candidates: candidates.clone(),
            tax_labels: query.setup.tax_labels.clone(),
            recorder: query.seeker.recorder.clone(),
        };
        let image_links = query.seeker.image_links.clone();
        Ok(Running {
            service: self,
            content: ContentReader::new(candidates, query.request.best_rate_only, image_links),
            asked_at: Instant::now(),
            fanout: Fanout::start(asking, budget, self.settings.concurrency),
            gathered: Gathered::default(),
            stay: Arc::new(stay),
            place,
            timings,
            is_unconnected,
            query,
        })
    }
}

async fn default_currency(organization_id: Option<i64>) -> Text {
    let default = match organization_id {
        Some(id) => organizations::default_currency(id).await,
        None => Ok(None),
    };
    // A search is worth more than its default: prices in dollars are still prices.
    let default = default.unwrap_or_else(|error| {
        tracing::warn!(%error, "cannot read the currency of an organization");
        None
    });
    let currency = default.filter(|currency| !currency.is_empty());
    currency.map_or(DEFAULT_CURRENCY.into(), Text::from)
}

/// How many hotels this search looks at. A deep page needs more of them than the setting, four for
/// each hotel up to its end, because some have no offer and some are filtered out.
fn cap_for(setting: i64, request: &Request) -> Cap {
    let reach = (request.offset + request.limit).saturating_mul(4).min(MAX_PAGING_REACH);
    Cap::new(setting.max(reach as i64))
}

async fn query_note(recorder: Option<&Recorder>, run: &Run) {
    if let Some(recorder) = recorder {
        let note = Meta::from_iter([
            ("id".to_owned(), json!(run.id)),
            ("reused".to_owned(), json!(run.reused)),
        ]);
        recorder.note("search_run", note).await;
    }
}

impl Query {
    fn caller(&self) -> Caller {
        Caller {
            tenant: self.seeker.tenant.clone(),
            organization_id: self.organization_id,
            sees_suppliers: self.seeker.sees_suppliers,
            point_of_sale: self.access.point_of_sale.clone(),
            candidate_cap: self.cap.get(),
            allowed_suppliers: self.access.suppliers.clone(),
        }
    }

    async fn note_run(&self, run: &Run) {
        query_note(self.seeker.recorder.as_ref(), run).await;
    }

    /// The supplier properties behind the hotels, as far as the caller may be served by them.
    async fn members(&self, hotels: &[Candidate]) -> Result<Vec<Member>> {
        if hotels.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<&str> = hotels.iter().map(|hotel| &*hotel.hotel_id).collect();
        let members = hotels::members(&ids).await;
        let mut members = members.map_err(|error| failed("member expansion failed", &error))?;
        members.retain(|member| self.access.allows(&member.supplier_code) && self.has_account(&member.supplier_code));
        Ok(members)
    }

    /// Whether the account the caller is bound to can sell. The main account never steps in for one
    /// that cannot, so then the supplier is closed.
    fn has_account(&self, supplier_code: &str) -> bool {
        self.access.account(supplier_code).is_none_or(|account| {
            let connections = &self.setup.connections;
            connections
                .for_sale(self.organization_id, supplier_code, Some(account))
                .is_some()
        })
    }

    fn is_foreign(&self, member: &Member) -> bool {
        ![0, self.organization_id].contains(&member.supplier_organization_id)
    }

    /// Which supplier is asked for what. A property of another organization's supplier is never asked
    /// for, but its content can still describe the hotel.
    fn plan(&self, hotels: Arc<[Candidate]>, members: &[Member]) -> (Candidates, Plan) {
        let places: HashMap<&str, u32> = hotels.iter().map(|hotel| &*hotel.hotel_id).zip(0..).collect();
        let mut hotel_of = HashMap::with_capacity(members.len());
        let mut fallback_of: HashMap<Text, Text> = HashMap::with_capacity(hotels.len());
        let mut asked = Vec::with_capacity(members.len());
        for member in members {
            let Some(&place) = places.get(&*member.hotel_id) else {
                continue;
            };
            let property_id: Text = member.property_id.as_str().into();
            let hotel_id = &hotels[place as usize].hotel_id;
            // The first one stands in when no member is the primary one.
            if member.is_primary || !fallback_of.contains_key(hotel_id) {
                fallback_of.insert(hotel_id.clone(), property_id.clone());
            }
            if self.is_foreign(member) {
                continue;
            }
            hotel_of.insert(property_id, place);
            asked.push(plan::Member {
                supplier_id: member.supplier_id,
                supplier_code: &member.supplier_code,
                property_id: &member.property_id,
                country_code: &member.country_code,
            });
        }
        let plan = plan(asked, |code| {
            let connections = &self.setup.connections;
            connections
                .for_sale(self.organization_id, code, self.access.account(code))
                .cloned()
        });
        drop(places);
        let candidates = Candidates {
            hotels,
            hotel_of,
            fallback_of,
        };
        (candidates, plan)
    }

    fn question(&self, is_for_one_hotel: bool) -> Question {
        Question {
            checkin: self.request.checkin,
            checkout: self.request.checkout,
            party: self.request.party.clone(),
            currency: self.request.currency.to_string(),
            nationality: self.request.nationality.clone(),
            point_of_sale: self.access.point_of_sale.clone(),
            is_for_one_hotel,
        }
    }

    fn outcome(&self, priced: Arc<Priced>, timings: Timings, run: Option<Run>) -> Outcome {
        Outcome {
            priced,
            request: self.request.clone(),
            audience: self.seeker.audience,
            now: self.now,
            started: self.started,
            timings,
            supplier_timings: Vec::new(),
            run,
            recorder: self.seeker.recorder.clone(),
            is_final: true,
        }
    }
}

/// A search whose suppliers are asked.
pub(crate) struct Running<'s> {
    service: &'s SearchService,
    query: Query,
    pub place: Found,
    content: ContentReader,
    fanout: Fanout,
    gathered: Gathered,
    stay: Arc<SearchedStay>,
    asked_at: Instant,
    timings: Timings,
    /// There are supplier properties, but no connection to any of their suppliers.
    is_unconnected: bool,
}

impl Running<'_> {
    /// The next answer of a supplier; `None` when all are here. Giving up on the future loses
    /// nothing.
    pub async fn next(&mut self) -> Option<Reply> {
        self.fanout.next().await
    }

    /// How many jobs the suppliers have, and how many of them are done.
    pub fn progress(&self) -> (usize, usize) {
        (self.fanout.jobs().len(), self.gathered.done)
    }

    /// Takes in an answer and makes its offers quotable. Returns whether a new page is worth making.
    pub fn take(&mut self, reply: Reply) -> bool {
        let job = &self.fanout.jobs()[reply.job];
        let code = job.supplier.code();
        let seller = Seller {
            supplier_id: job.supplier_id,
            account_id: self.query.access.account(code),
        };
        let pool = reply.offers.as_ref().ok().cloned();
        let has_changed = self.gathered.add(code, reply);
        if let Some(pool) = pool.filter(|_| has_changed) {
            self.content.want(&pool);
            let elapsed = SignedDuration::try_from(self.query.started.elapsed()).unwrap_or_default();
            let now = self.query.now.saturating_add(elapsed).unwrap_or(self.query.now);
            self.service.offers.keep(pool, self.stay.clone(), seller, now);
        }
        has_changed
    }

    /// What there is by now, for a page of a stream.
    pub async fn so_far(&mut self) -> Result<Outcome> {
        let outcome = self.outcome(true).await?;
        Ok(Outcome {
            is_final: false,
            ..outcome
        })
    }

    /// The end of the search, once every supplier has answered or failed.
    pub async fn finish(mut self) -> Result<Outcome> {
        for call in self.gathered.timings() {
            let took = Duration::from_millis(call.duration_ms);
            metrics::supplier_call(&call.supplier, took, !call.error.is_empty());
        }
        let has_offers = !self.gathered.answers.is_empty();
        let failed_jobs = self.gathered.failed;
        if self.is_unconnected && self.query.access.suppliers.is_none() {
            return Err(failed(
                "availability lookup failed",
                &"no supplier of these hotels is connected",
            ));
        }
        if failed_jobs > 0 && !has_offers {
            return Err(failed(
                "availability lookup failed",
                &"no supplier has answered with offers",
            ));
        }
        if failed_jobs > 0 {
            tracing::warn!(failed_jobs, "a search is answered without some suppliers");
        }
        let outcome = self.outcome(failed_jobs > 0).await?;
        for (stage, milliseconds) in [
            ("resolve", outcome.timings.resolve_ms),
            ("candidates", outcome.timings.candidates_ms),
            ("fanout", outcome.timings.fanout_ms),
            ("pricing", outcome.timings.pricing_ms),
        ] {
            metrics::search_stage(stage, Duration::from_millis(milliseconds));
        }
        Ok(outcome)
    }

    async fn outcome(&mut self, is_partial: bool) -> Result<Outcome> {
        let waited = self.asked_at.elapsed();
        let reading = Instant::now();
        self.content.read(&self.service.amenities).await?;
        self.timings.pricing_ms += milliseconds(reading.elapsed());
        self.timings.fanout_ms = milliseconds(waited);
        let priced = Priced {
            destination: self.place.destination.clone(),
            cap: self.query.cap.get(),
            is_truncated: self.place.selected.is_truncated,
            catalogue: self.content.catalogue.clone(),
            answers: self.gathered.answers.clone(),
            is_partial,
            fx: self.query.setup.fx.clone(),
            priority: self.query.setup.priority.clone(),
        };
        Ok(Outcome {
            supplier_timings: self.gathered.timings(),
            ..self.query.outcome(Arc::new(priced), self.timings, None)
        })
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::cap_for;
    use crate::request::Draft;

    #[test]
    fn a_deep_page_looks_at_more_hotels_up_to_a_limit() {
        let cap = |setting, offset| {
            let body = format!(
                r#"{{"checkin": "2027-06-01", "checkout": "2027-06-03", "region_id": "1", "limit": 50, "offset": {offset}}}"#
            );
            let request = Draft::from_json(body.as_bytes()).unwrap().check(date(2026, 12, 24));
            cap_for(setting, &request.unwrap()).get()
        };
        assert_eq!(
            [0, 100, 450, 5000].map(|offset| cap(150, offset)),
            [200, 600, 2000, 2000]
        );
        assert_eq!(cap(3000, 5000), 3000);
    }
}
