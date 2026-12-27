//! What a search found, and the answer made from it.
//!
//! An [`Outcome`] owns the offers and the content; an [`Answer`] borrows from it and is priced when it
//! is asked for. So a kept search and every page of a stream go through the same few lines, and the
//! pages of a slow client that are never sent are never priced.

use std::sync::Arc;

use abeds_foundation::metrics;
use abeds_sessionlog::{Meta, Recorder};
use jiff::Timestamp;
use serde::Serialize;
use serde_json::json;
use tokio::time::Instant;

use crate::answer::Hotel;
use crate::fanout::{SupplierTiming, milliseconds};
use crate::page::one;
use crate::run::Run;
use crate::{
    Answers, Audience, Catalogue, Destination, Facets, FxTable, Page, Request, Search, SupplierPriority, page,
};

/// Everything a search learned, and all that a kept one keeps.
pub(crate) struct Priced {
    pub destination: Destination,
    pub cap: usize,
    pub is_truncated: bool,
    pub catalogue: Arc<Catalogue>,
    pub answers: Answers,
    /// A supplier failed, or did not answer yet.
    pub is_partial: bool,
    /// Kept with the offers, so that a price does not move between two pages of a kept search when
    /// the rates change.
    pub fx: Arc<FxTable>,
    pub priority: Arc<SupplierPriority>,
}

/// A finished search, or a streamed one at some moment.
pub struct Outcome {
    pub(crate) priced: Arc<Priced>,
    pub(crate) request: Arc<Request>,
    pub(crate) audience: Audience,
    pub(crate) now: Timestamp,
    pub(crate) started: Instant,
    pub(crate) timings: Timings,
    /// Every supplier call and how long it took, for the metrics. Empty for a kept search, which
    /// asked nobody.
    pub supplier_timings: Vec<SupplierTiming>,
    /// The kept search behind the answer. `None` when it was not kept.
    pub run: Option<Run>,
    pub(crate) recorder: Option<Recorder>,
    /// Not one of the earlier pages of a stream.
    pub(crate) is_final: bool,
}

/// Where the time of a search went, in milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Timings {
    /// Finding out which place was meant.
    pub resolve_ms: u64,
    /// Reading its hotels.
    pub candidates_ms: u64,
    /// Waiting for the suppliers.
    pub fanout_ms: u64,
    /// Reading the supplier properties behind the hotels and the content of what was offered.
    pub pricing_ms: u64,
    /// Making the page: the hotels are priced, counted, filtered and ordered in one go.
    pub filter_ms: u64,
}

/// The answer to a search.
#[derive(Debug, Serialize)]
pub struct Answer<'a> {
    pub status: &'static str,
    pub execution_time_ms: u64,
    pub checkin_date: String,
    pub checkout_date: String,
    pub nights: u32,
    pub currency: &'a str,
    /// The adults of the first room.
    pub occupancy: u32,
    /// The requested rooms; left out for a single one.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub occupancies: Vec<Party<'a>>,
    /// How many hotels the filters leave.
    pub total_matched: usize,
    pub returned: usize,
    pub limit: usize,
    pub offset: usize,
    pub sort: &'static str,
    /// Something is missing: a supplier failed or has yet to answer, or an offer is in a currency
    /// without an exchange rate and could not be compared.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub partial_results: bool,
    pub resolved_destination: &'a Destination,
    pub facets: Facets,
    pub candidate_set: CandidateSet,
    pub timings: Timings,
    /// For operators only, because it names the suppliers.
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    pub supplier_timings: &'a [SupplierTiming],
    pub properties: Vec<Hotel<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search_run: Option<&'a Run>,
}

/// One requested room.
#[derive(Debug, Serialize)]
pub struct Party<'a> {
    pub adults: u32,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    pub children_ages: &'a [u32],
}

/// How much of the place the search looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct CandidateSet {
    pub examined: usize,
    pub cap: usize,
    /// The place has more hotels than were examined.
    pub truncated: bool,
}

impl Outcome {
    /// How many offers were found. They are most of what a kept search takes.
    pub fn offers(&self) -> usize {
        self.priced.answers.len()
    }

    /// The page the request asks for. The last answer of a search leaves a note in the session log.
    pub async fn answer(&self) -> Answer<'_> {
        let answer = self.page();
        if let Some(recorder) = self.recorder.as_ref().filter(|_| self.is_final) {
            let note = Meta::from_iter([
                ("best_rate_only".to_owned(), json!(self.request.best_rate_only)),
                ("properties_count".to_owned(), json!(answer.total_matched)),
                ("returned_count".to_owned(), json!(answer.returned)),
                ("total_matched".to_owned(), json!(answer.total_matched)),
            ]);
            recorder.note("selection", note).await;
        }
        answer
    }

    /// What was asked for, with everything that was filled in.
    pub fn request(&self) -> &Request {
        &self.request
    }

    /// One hotel of the answer, also when the page has no place for it.
    pub fn hotel(&self, hotel_id: &str) -> Option<Hotel<'_>> {
        one(hotel_id, &self.priced.answers, &self.search())
    }

    /// Whether every offer of an earlier outcome of the same search is here too. A supplier that is
    /// asked twice replaces its first answer, and a client may still hold an offer of that one.
    pub fn has_all_of(&self, earlier: &Self) -> bool {
        self.priced.answers.has_all_of(&earlier.priced.answers)
    }

    fn search(&self) -> Search<'_> {
        Search {
            catalogue: &self.priced.catalogue,
            request: &self.request,
            fx: &self.priced.fx,
            priority: &self.priced.priority,
            audience: self.audience,
            now: self.now,
        }
    }

    /// Prices the page the request asks for, as often as somebody reads it. It leaves no note.
    pub fn page(&self) -> Answer<'_> {
        let Priced {
            destination,
            cap,
            is_truncated,
            catalogue,
            answers,
            is_partial,
            ..
        } = &*self.priced;
        let request = &*self.request;
        let making = Instant::now();
        let Page {
            facets,
            total,
            has_unknown_currency,
            hotels,
        } = page(answers, &self.search());
        let making = making.elapsed();
        if self.is_final {
            metrics::search_stage("filter", making);
        }

        let occupancies = match &request.party[..] {
            [_] => Vec::new(),
            rooms => rooms
                .iter()
                .map(|room| Party {
                    adults: room.adults,
                    children_ages: &room.children_ages,
                })
                .collect(),
        };
        Answer {
            status: "SUCCESS",
            execution_time_ms: milliseconds(self.started.elapsed()),
            checkin_date: request.checkin.to_string(),
            checkout_date: request.checkout.to_string(),
            nights: request.nights,
            currency: &request.currency,
            occupancy: request.party.first().map_or(0, |room| room.adults),
            occupancies,
            total_matched: total,
            returned: hotels.len(),
            limit: request.limit,
            offset: request.offset,
            sort: request.sort.as_str(),
            partial_results: *is_partial || has_unknown_currency,
            resolved_destination: destination,
            facets,
            candidate_set: CandidateSet {
                examined: catalogue.candidates.hotels.len(),
                cap: *cap,
                truncated: *is_truncated,
            },
            timings: Timings {
                filter_ms: milliseconds(making),
                ..self.timings
            },
            supplier_timings: if self.audience == Audience::Operator {
                &self.supplier_timings
            } else {
                &[]
            },
            properties: hotels,
            search_run: self.run.as_ref(),
        }
    }
}
