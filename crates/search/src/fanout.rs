//! Asks the suppliers for prices, all at once and none for longer than its time.
//!
//! ```text
//! plan -> jobs -> Fanout -> next, next, ...     one Reply for every finished call
//!                             └> Gathered       the offers to make a page from, and how each job went
//! ```
//!
//! # Time limits
//!
//! An ordinary search asks once and waits for as long as its [`Budget`] says. A streamed search wants
//! something to show early. A supplier that can be told a time limit answers within it with what it
//! has by then, so it is asked once for each step of a ladder, all at the same time:
//!
//! ```text
//! 2 s  ├──────┤                     a few offers
//! 4 s  ├─────────────┤              more, in place of the first ones
//! 8 s  ├───────────────────────────┤  the answer an ordinary search would have got
//! ```
//!
//! All other suppliers are asked once, with the longest limit. A job has failed when its longest call
//! failed, whatever the shorter ones did; the offers they brought are real and stay.
//!
//! # When there are more calls than places
//!
//! A search has a limited number of calls open. The first call of every job goes first, so that every
//! supplier shows up early; then the longest ones, which decide the outcome; then the rest. A shorter
//! call that had to wait is useless once its time is almost over, or once the longest one has
//! answered. It is then skipped, and nobody hears of it but the session log.

use std::collections::VecDeque;
use std::num::NonZeroUsize;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::Duration;

use abeds_sessionlog::{Meta, Recorder};
use abeds_supplier::{RoomOccupancy, SearchRequest};
use futures_util::FutureExt as _;
use jiff::civil::Date;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::task::JoinSet;
use tokio::time::Instant;

use crate::catalogue::Candidates;
use crate::plan::Job;
use crate::tax_labels::TaxLabels;
use crate::{Answers, Pool, intake};

/// A call that got its place within this time was not late. Later ones lose their lateness in steps
/// of it, so that a supplier is told a round number.
const LATENESS_STEP: Duration = Duration::from_millis(100);

/// The steps a stream to an API client asks with, as far as they are below the longest limit.
const STREAM_STEPS: [Duration; 3] = [Duration::from_secs(2), Duration::from_secs(4), Duration::from_secs(8)];

/// How long the suppliers get.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Budget {
    /// From short to long, at least one.
    limits: Vec<Duration>,
    is_told: bool,
}

impl Budget {
    /// One call each. The suppliers are not told the limit: one with a limit of its own keeps that,
    /// and it has to be the shorter one.
    pub fn once(limit: Duration) -> Self {
        Self {
            limits: vec![limit],
            is_told: false,
        }
    }

    /// One call for each of `limits` to every supplier that can be told one. `None` without any limit
    /// above zero.
    pub fn ladder(limits: impl IntoIterator<Item = Duration>) -> Option<Self> {
        let mut limits: Vec<Duration> = limits.into_iter().filter(|limit| !limit.is_zero()).collect();
        limits.sort_unstable();
        limits.dedup();
        (!limits.is_empty()).then_some(Self { limits, is_told: true })
    }

    /// The ladder of a stream to an API client, which gets as long as an ordinary search: `longest`.
    pub fn for_stream(longest: Duration) -> Self {
        let steps = STREAM_STEPS.into_iter().filter(|&step| step < longest);
        Self {
            limits: steps.chain([longest]).collect(),
            is_told: true,
        }
    }

    fn longest(&self) -> Duration {
        *self.limits.last().expect("a budget has a limit")
    }
}

/// What every supplier is asked, besides its own properties.
#[derive(Clone, Debug)]
pub struct Question {
    pub checkin: Date,
    pub checkout: Date,
    pub party: Vec<RoomOccupancy>,
    pub currency: String,
    pub nationality: String,
    /// The country of the agency or client that sells, which is not the guest's.
    pub point_of_sale: String,
    /// The traveller named one hotel and not a destination.
    pub is_for_one_hotel: bool,
}

/// Everything the calls of one search share.
pub struct Asking {
    pub jobs: Vec<Job>,
    pub question: Question,
    pub candidates: Arc<Candidates>,
    pub tax_labels: Arc<TaxLabels>,
    /// Records who was asked for what and how it went.
    pub recorder: Option<Recorder>,
}

/// The calls of one search. Dropping it breaks off those that are still running.
pub struct Fanout {
    asking: Arc<Asking>,
    waiting: VecDeque<Call>,
    /// `None` is a skipped call.
    running: JoinSet<Option<Reply>>,
    concurrency: NonZeroUsize,
    started: Instant,
    /// The jobs whose longest call brought an answer: a shorter one has nothing to add.
    is_settled: Vec<bool>,
}

#[derive(Clone, Copy)]
struct Call {
    job: usize,
    tier: usize,
    /// How many calls the job makes.
    tiers: usize,
    limit: Duration,
    is_told: bool,
}

impl Call {
    fn is_last(self) -> bool {
        self.tier + 1 == self.tiers
    }
}

/// A finished call.
pub struct Reply {
    pub job: usize,
    /// Counts the time limits of the job, the shortest being 0.
    pub tier: usize,
    /// It was the longest call of the job, so it says whether the job succeeded.
    pub is_last: bool,
    pub took: Duration,
    /// The offers, or what went wrong in words for the log and for operators.
    pub offers: Result<Arc<Pool>, String>,
}

impl Fanout {
    /// Starts the first calls. `concurrency` limits how many are open at a time.
    pub fn start(asking: Asking, budget: &Budget, concurrency: NonZeroUsize) -> Self {
        let mut fanout = Self {
            waiting: calls(&asking.jobs, budget),
            running: JoinSet::new(),
            concurrency,
            started: Instant::now(),
            is_settled: vec![false; asking.jobs.len()],
            asking: Arc::new(asking),
        };
        fanout.fill_places();
        fanout
    }

    pub fn jobs(&self) -> &[Job] {
        &self.asking.jobs
    }

    /// The next finished call, in the order in which they finish; `None` after the last one.
    ///
    /// Giving up on the future loses nothing, so it can be awaited beside a timer.
    pub async fn next(&mut self) -> Option<Reply> {
        loop {
            let finished = self.running.join_next().await?;
            let reply = finished.expect("a call catches its own panics and is never aborted");
            if let Some(Reply {
                job,
                is_last: true,
                offers: Ok(_),
                ..
            }) = reply
            {
                self.is_settled[job] = true;
            }
            self.fill_places();
            if reply.is_some() {
                return reply;
            }
        }
    }

    fn fill_places(&mut self) {
        while self.running.len() < self.concurrency.get()
            && let Some(call) = self.waiting.pop_front()
        {
            let asking = self.asking.clone();
            match self.time_for(call) {
                Ok(limit) => self.running.spawn(async move { Some(asking.ask(call, limit).await) }),
                Err(skipped) => self.running.spawn(async move {
                    asking.note_skipped(call, skipped).await;
                    None
                }),
            };
        }
    }

    /// How long a call gets that gets its place now. The longest one always gets all of its time.
    fn time_for(&self, call: Call) -> Result<Duration, Skipped> {
        let waited = self.started.elapsed();
        let late = waited - Duration::from_nanos((waited.as_nanos() % LATENESS_STEP.as_nanos()) as u64);
        if call.is_last() || late.is_zero() {
            return Ok(call.limit);
        }
        let left = call.limit.saturating_sub(late);
        if self.is_settled[call.job] {
            Err(Skipped {
                left,
                reason: "full_budget_answered",
            })
        } else if left.is_zero() || left < call.limit / 2 {
            Err(Skipped {
                left,
                reason: "too_late",
            })
        } else {
            Ok(left)
        }
    }
}

struct Skipped {
    left: Duration,
    reason: &'static str,
}

/// Every call of the search in the order in which they get their places.
fn calls(jobs: &[Job], budget: &Budget) -> VecDeque<Call> {
    let tiers = budget.limits.len();
    let call = |job, tier, tiers, limit| Call {
        job,
        tier,
        tiers,
        limit,
        is_told: budget.is_told,
    };
    let laddered = |job: &Job| tiers > 1 && job.supplier.honours_engine_timeout();
    let first = jobs.iter().enumerate().map(|(at, job)| {
        if laddered(job) {
            call(at, 0, tiers, budget.limits[0])
        } else {
            call(at, 0, 1, budget.longest())
        }
    });
    let further = std::iter::once(tiers - 1).chain(1..(tiers - 1).max(1));
    let further = further.flat_map(|tier| {
        let jobs = jobs.iter().enumerate().filter(|(_, job)| laddered(job));
        jobs.map(move |(at, _)| call(at, tier, tiers, budget.limits[tier]))
    });
    first.chain(further).collect()
}

impl Asking {
    async fn ask(&self, call: Call, limit: Duration) -> Reply {
        let Job {
            supplier, property_ids, ..
        } = &self.jobs[call.job];
        let code = supplier.code();
        let question = &self.question;
        let request = SearchRequest {
            property_codes: property_ids,
            checkin: question.checkin,
            checkout: question.checkout,
            occupancy: &question.party,
            currency: &question.currency,
            nationality: &question.nationality,
            point_of_sale_country: &question.point_of_sale,
            engine_timeout: call.is_told.then_some(limit),
            single_hotel: question.is_for_one_hotel,
        };
        self.note(call, limit, "", self.asked(property_ids.len())).await;

        let started = Instant::now();
        // A supplier's bug costs its own offers and not the search.
        let answer = AssertUnwindSafe(tokio::time::timeout(limit, supplier.search(&request)));
        let answer = answer.catch_unwind().await;
        let took = started.elapsed();
        let offers = match answer {
            Ok(Ok(Ok(offers))) => Ok(offers),
            Ok(Ok(Err(error))) => Err(error.to_string()),
            Ok(Err(_)) => Err(format!("timed out after {limit:?}")),
            Err(_) => Err("the supplier's code panicked".to_owned()),
        };

        let duration = json!(milliseconds(took));
        match &offers {
            Ok(offers) => {
                let found = [("offers_count", json!(offers.len())), ("duration_ms", duration)];
                self.note(call, limit, ":offers", found).await;
            }
            Err(error) => {
                if call.is_last() {
                    tracing::error!(supplier = code, properties = property_ids.len(), %error, "supplier search failed");
                } else {
                    tracing::debug!(supplier = code, tier = call.tier, %error, "a shorter supplier search failed");
                }
                let failed = [("error", json!(error)), ("duration_ms", duration)];
                self.note(call, limit, ":error", failed).await;
            }
        }
        Reply {
            job: call.job,
            tier: call.tier,
            is_last: call.is_last(),
            took,
            offers: offers.map(|offers| Arc::new(intake::pool(&offers, &self.candidates, &self.tax_labels))),
        }
    }

    fn asked(&self, properties: usize) -> [(&'static str, Value); 5] {
        let question = &self.question;
        let party = question.party.iter();
        let party: Vec<Value> = party
            .map(|room| json!({ "adults": room.adults, "children_ages": room.children_ages }))
            .collect();
        [
            ("property_codes", json!(properties)),
            ("checkin", json!(question.checkin.to_string())),
            ("checkout", json!(question.checkout.to_string())),
            ("occupancy", json!(party)),
            ("currency", json!(question.currency)),
        ]
    }

    async fn note_skipped(&self, call: Call, skipped: Skipped) {
        let fields = [
            ("tier_seconds", json!(call.limit.as_secs_f64())),
            ("remaining_seconds", json!(skipped.left.as_secs_f64())),
            ("reason", json!(skipped.reason)),
        ];
        self.note(call, call.limit, ":skipped", fields).await;
    }

    async fn note(
        &self,
        call: Call,
        limit: Duration,
        event: &str,
        fields: impl IntoIterator<Item = (&'static str, Value)>,
    ) {
        let Some(recorder) = &self.recorder else { return };
        let code = self.jobs[call.job].supplier.code();
        let mut meta: Meta = fields
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value))
            .collect();
        meta.insert("supplier".to_owned(), json!(code));
        meta.insert("timeout_seconds".to_owned(), json!(limit.as_secs_f64()));
        if call.tiers > 1 {
            meta.insert("tier".to_owned(), json!(call.tier));
            meta.insert("tiers".to_owned(), json!(call.tiers));
        }
        recorder.note(&format!("fanout:{code}{event}"), meta).await;
    }
}

/// How long a supplier took. Only operators see it, because it names the supplier.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SupplierTiming {
    pub supplier: String,
    pub duration_ms: u64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
}

/// The replies of a search so far.
#[derive(Default)]
pub struct Gathered {
    pub answers: Answers,
    /// The longest call of every job that has finished, in the order in which the jobs first did.
    timings: Vec<Timed>,
    /// How many jobs are done, whether they succeeded or not.
    pub done: usize,
    /// How many of them failed.
    pub failed: usize,
}

struct Timed {
    job: usize,
    tier: usize,
    timing: SupplierTiming,
}

impl Gathered {
    /// Takes in a reply of `supplier_code`. Returns whether the offers of the search are other ones
    /// now, so that a new page is worth making.
    pub fn add(&mut self, supplier_code: &str, reply: Reply) -> bool {
        let timing = SupplierTiming {
            supplier: supplier_code.to_owned(),
            duration_ms: milliseconds(reply.took),
            error: reply.offers.as_ref().err().cloned().unwrap_or_default(),
        };
        let timed = Timed {
            job: reply.job,
            tier: reply.tier,
            timing,
        };
        match self.timings.iter_mut().find(|known| known.job == reply.job) {
            None => self.timings.push(timed),
            Some(known) if known.tier < reply.tier => *known = timed,
            Some(_) => {}
        }
        if reply.is_last {
            self.done += 1;
            self.failed += usize::from(reply.offers.is_err());
        }
        let Ok(pool) = reply.offers else { return false };
        self.answers.put(reply.job, reply.tier, pool)
    }

    /// One entry per job, by supplier. The jobs of one supplier are in the order in which they
    /// finished.
    pub fn timings(&self) -> Vec<SupplierTiming> {
        let mut timings: Vec<_> = self.timings.iter().map(|timed| timed.timing.clone()).collect();
        timings.sort_by(|a, b| a.supplier.cmp(&b.supplier));
        timings
    }
}

pub(crate) fn milliseconds(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}
