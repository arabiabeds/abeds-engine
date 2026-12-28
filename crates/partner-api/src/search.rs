//! What the searches of REST and gRPC share: who searches, which places a route takes, and the
//! engine's answer in the words of v1.

use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::Duration;

use abeds_auth::Principal;
use abeds_foundation::error::{ApiError, Code};
use abeds_foundation::image_links::ImageLinks;
use abeds_search::answer::{Hotel, RatePlan, Room};
use abeds_search::facets::{Count, Range};
use abeds_search::offer::{BedOption, Board, Confirmation};
use abeds_search::{
    Answer, Audience, Changes, Facets, Request, Revision, SearchService, SearchStream, Seeker, SentPage,
};
use abeds_sessionlog::{Meta, Recorder};
use futures_util::FutureExt as _;
use jiff::Timestamp;
use serde_json::json;
use tokio::sync::mpsc;
use tokio::time::{Instant, timeout_at};

use crate::v1;
use crate::v1::search::SearchEvent;

/// What the endpoints search with.
pub struct Searches {
    pub service: Arc<SearchService>,
    /// `Timestamp::now`, except in a test.
    pub clock: fn() -> Timestamp,
    /// How long a search may take altogether. The suppliers have a shorter limit of their own; this
    /// one is for the case that something else does not end.
    pub ceiling: Duration,
    pub images: PartnerImages,
}

/// How partners get the addresses of images: as ours when there is something to sign them with, else
/// as the supplier sent them.
#[derive(Clone, Default)]
pub struct PartnerImages(pub Option<Arc<ImageLinks>>);

impl PartnerImages {
    /// Our own staff always get the supplier's address: our endpoint serves the addresses of partners
    /// only, and an operator's browser is none of them.
    pub(crate) fn of(&self, caller: &Principal) -> Option<Arc<ImageLinks>> {
        self.0.clone().filter(|_| matches!(caller, Principal::Partner(_)))
    }
}

impl Searches {
    pub fn new(service: Arc<SearchService>) -> Self {
        Self {
            service,
            clock: Timestamp::now,
            ceiling: Duration::from_secs(20),
            images: PartnerImages::default(),
        }
    }

    /// The caller as the engine knows them. What they are shown is a partner's answer, even when a
    /// portal session calls.
    pub fn seeker(&self, caller: &Principal, recorder: Option<Recorder>) -> Seeker {
        Seeker {
            tenant: caller.commerce_tenant(),
            organization_id: caller.organization_id(),
            sees_suppliers: sees_suppliers(caller),
            audience: Audience::Partner,
            kept: None,
            image_links: self.images.of(caller),
            recorder,
        }
    }
}

pub fn took_too_long() -> ApiError {
    ApiError::new(Code::Internal, "the search took too long to complete")
}

/// Why there is no next revision.
pub(crate) enum Ended {
    TooLate,
    Failed(ApiError),
}

impl From<Ended> for ApiError {
    fn from(ended: Ended) -> Self {
        match ended {
            Ended::TooLate => took_too_long(),
            Ended::Failed(error) => error,
        }
    }
}

/// A streamed search and the moment it has to be over.
pub(crate) struct Revisions {
    stream: SearchStream,
    started: Instant,
    ends_at: Instant,
}

impl Revisions {
    pub fn start(searches: &Searches, seeker: Seeker, request: Request, now: Timestamp) -> Self {
        let budget = searches.service.stream_budget();
        let started = Instant::now();
        Self {
            stream: searches.service.stream(seeker, request, now, budget),
            started,
            ends_at: started + searches.ceiling,
        }
    }

    pub async fn next(&mut self) -> Result<Arc<Revision>, Ended> {
        match timeout_at(self.ends_at, self.stream.next()).await {
            Ok(Some(Ok(revision))) => Ok(revision),
            Ok(Some(Err(error))) => Err(Ended::Failed(error)),
            Ok(None) => Err(Ended::Failed(ApiError::new(
                Code::Internal,
                "the search ended without a complete answer",
            ))),
            Err(_) => Err(Ended::TooLate),
        }
    }
}

pub(crate) enum Stopped {
    ClientLeft,
    Failed(ApiError),
}

/// The messages of a stream on their way to the client.
pub(crate) struct Sending<Message> {
    messages: mpsc::Sender<Message>,
    pub sent: usize,
    pub first_after_ms: u64,
}

impl<Message> Sending<Message> {
    /// The channel should hold one message. The search does not wait for a slow client: what it
    /// finds in the meantime comes as one larger message.
    pub fn new(messages: mpsc::Sender<Message>) -> Self {
        Self {
            messages,
            sent: 0,
            first_after_ms: 0,
        }
    }

    /// Sends a `message` for every revision, and gives the final answer as the `log` wants it.
    pub async fn send_all(
        &mut self,
        first: Arc<Revision>,
        mut revisions: Revisions,
        message: impl Fn(&Revision, &Answer, &mut SentPage) -> Result<Message, ApiError>,
        log: impl Fn(&Answer) -> Vec<u8>,
    ) -> Result<Vec<u8>, Stopped> {
        let mut page = SentPage::default();
        let mut revision = first;
        let sending = AssertUnwindSafe(async {
            loop {
                let answer = revision.outcome.answer().await;
                let message = message(&revision, &answer, &mut page).map_err(Stopped::Failed)?;
                self.messages.send(message).await.map_err(|_| Stopped::ClientLeft)?;
                self.sent += 1;
                if self.sent == 1 {
                    self.first_after_ms = revisions.started.elapsed().as_millis() as u64;
                }
                if revision.is_complete {
                    return Ok(log(&answer));
                }
                drop(answer);
                // Nobody waits for the suppliers any more once the client has left.
                let next = tokio::select! {
                    next = revisions.next() => next,
                    () = self.messages.closed() => return Err(Stopped::ClientLeft),
                };
                revision = next.map_err(|ended| Stopped::Failed(ended.into()))?;
            }
        });
        sending.catch_unwind().await.unwrap_or_else(|_| {
            tracing::error!("a search stream panicked");
            Err(Stopped::Failed(ApiError::new(Code::Internal, "internal server error")))
        })
    }

    /// Tells the client about a failure. One that has left as well needs no answer any more.
    pub async fn fail(&self, message: Message) {
        let _ = self.messages.send(message).await;
    }
}

/// The two searches of v1. They take the same request, and each refuses the other's places, so that
/// a mixed request never searches somewhere the partner did not mean.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Places {
    Location,
    Properties,
}

impl Places {
    pub fn check(self, request: &Request) -> Result<(), ApiError> {
        let has_ids = !request.property_ids.is_empty();
        let has_place = !request.destination.is_empty() || !request.region_id.is_empty() || request.around.is_some();
        match self {
            Self::Location if has_ids => Err(ApiError::invalid(
                "property_ids cannot be used in a location search; use /search/by-property or omit property_ids",
            )
            .with_field("property_ids")),
            Self::Properties if has_place => Err(ApiError::invalid(
                "location parameters (destination, region_id, geo) cannot be used in a property search; use \
                 /search/by-location",
            )),
            // A viewport is not refused beside ids, but it is no replacement for them.
            Self::Properties if !has_ids => {
                Err(ApiError::invalid("property search requires at least one property ID").with_field("property_ids"))
            }
            _ => Ok(()),
        }
    }
}

/// What the list of sessions shows about a search.
pub fn summary(request: &Request) -> Meta {
    let mut fields = Meta::from_iter([
        ("checkin".to_owned(), json!(request.checkin.to_string())),
        ("checkout".to_owned(), json!(request.checkout.to_string())),
        (
            "occupancy".to_owned(),
            json!(request.party.first().map_or(0, |room| room.adults)),
        ),
        ("currency".to_owned(), json!(&*request.currency)),
    ]);
    let mut add = |name: &str, value| fields.insert(name.to_owned(), value);
    if !request.destination.is_empty() {
        add("destination", json!(request.destination));
    }
    if !request.region_id.is_empty() {
        add("region_id", json!(request.region_id));
    }
    if !request.property_ids.is_empty() {
        add("property_ids", json!(request.property_ids.len()));
    }
    if let [id] = &request.property_ids[..] {
        add("property_id", json!(id));
    }
    fields
}

/// The event that takes a client from the page it has to this one.
pub(crate) fn event(revision: &Revision, answer: &Answer, page: &mut SentPage) -> SearchEvent {
    let Changes { hotels, removed, order } = page.send(&answer.properties);
    SearchEvent {
        revision: revision.number as i64,
        complete: revision.is_complete,
        partial_results: answer.partial_results,
        properties: hotels.into_iter().map(Into::into).collect(),
        removed_property_ids: removed.iter().map(|id| id.to_string()).collect(),
        ordered_property_ids: texts(&order),
        summary: revision.is_complete.then(|| head(answer)),
        suppliers_total: revision.suppliers_total as i64,
        suppliers_answered: revision.suppliers_answered as i64,
        total_matched: answer.total_matched as i64,
    }
}

/// The answer without its hotels.
fn head(answer: &Answer) -> v1::search::Search {
    v1::search::Search {
        status: answer.status.to_owned(),
        execution_time_ms: answer.execution_time_ms as i64,
        checkin_date: answer.checkin_date.clone(),
        checkout_date: answer.checkout_date.clone(),
        nights: answer.nights.into(),
        currency: answer.currency.to_owned(),
        occupancy: answer.occupancy.into(),
        occupancies: answer
            .occupancies
            .iter()
            .map(|room| v1::search::Party {
                adults: room.adults.into(),
                children_ages: room.children_ages.iter().map(|&age| age.into()).collect(),
            })
            .collect(),
        total_matched: answer.total_matched as i64,
        returned: answer.returned as i64,
        limit: answer.limit as i64,
        offset: answer.offset as i64,
        sort: answer.sort.to_owned(),
        resolved_destination: v1::search::Destination {
            kind: answer.resolved_destination.kind.to_string(),
            label: answer.resolved_destination.label.to_string(),
            region_id: answer.resolved_destination.region_id.to_string(),
        },
        facets: (&answer.facets).into(),
        candidate_set: v1::search::CandidateSet {
            examined: answer.candidate_set.examined as i64,
            cap: answer.candidate_set.cap as i64,
            truncated: answer.candidate_set.truncated,
        },
        timings: v1::search::Timings {
            resolve_ms: answer.timings.resolve_ms as i64,
            candidates_ms: answer.timings.candidates_ms as i64,
            fanout_ms: answer.timings.fanout_ms as i64,
            pricing_ms: answer.timings.pricing_ms as i64,
            filter_ms: answer.timings.filter_ms as i64,
        },
        properties: Vec::new(),
    }
}

impl From<&Answer<'_>> for v1::search::Search {
    fn from(answer: &Answer) -> Self {
        Self {
            properties: all(&answer.properties),
            ..head(answer)
        }
    }
}

impl From<&Facets> for v1::search::Facets {
    /// Without the suppliers, which v1 does not name.
    fn from(facets: &Facets) -> Self {
        Self {
            amenities: all(&facets.amenities),
            themes: all(&facets.themes),
            tags: all(&facets.tags),
            categories: all(&facets.categories),
            room_tags: all(&facets.room_tags),
            board_types: all(&facets.board_types),
            refundability: all(&facets.refundability),
            price: facets.price.into(),
            star: facets.star.into(),
        }
    }
}

impl From<&Count> for v1::search::FacetValue {
    fn from(count: &Count) -> Self {
        Self {
            value: count.value.clone(),
            count: count.count as i64,
        }
    }
}

impl From<Range> for v1::search::Range {
    fn from(Range { min, max }: Range) -> Self {
        Self { min, max }
    }
}

impl From<&Hotel<'_>> for v1::search::Hotel {
    fn from(hotel: &Hotel) -> Self {
        Self {
            property_id: hotel.property_id.to_owned(),
            name: hotel.name.to_owned(),
            city: hotel.city.to_owned(),
            country_code: hotel.country_code.to_owned(),
            address: hotel.address.to_owned(),
            star_rating: hotel.star_rating,
            category_name: hotel.category_name.to_owned(),
            image_url: hotel.image_url.to_owned(),
            images: all(hotel.images),
            latitude: hotel.latitude,
            longitude: hotel.longitude,
            distance_km: hotel.distance_km,
            min_rate_per_night: hotel.min_rate_per_night,
            total_amount: hotel.total_amount,
            currency: hotel.currency.to_owned(),
            refundable: hotel.refundable,
            amenities: all(&hotel.amenities),
            themes: texts(&hotel.themes),
            property_tags: texts(&hotel.property_tags),
            room_tags: texts(&hotel.room_tags),
            rooms: all(&hotel.rooms),
        }
    }
}

impl From<&Room<'_>> for v1::search::HotelRoom {
    fn from(room: &Room) -> Self {
        Self {
            room_id: room.room_id.to_owned(),
            name: room.name.to_owned(),
            bed_summary: room.bed_summary.to_owned(),
            max_occupancy: room.max_occupancy.into(),
            room_category: room.room_category.to_owned(),
            images: all(room.images),
            amenities: all(&room.amenities),
            tags: texts(&room.tags),
            rates: all(&room.rates),
        }
    }
}

impl From<&RatePlan<'_>> for v1::search::RatePlan {
    fn from(rate: &RatePlan) -> Self {
        Self {
            rate_id: rate.rate_id.to_owned(),
            name: rate.name.to_owned(),
            refundable: rate.refundable,
            cancellation_policy: rate.cancellation_policy.to_string(),
            cancel_deadline: rate.cancel_deadline.to_string(),
            nightly_rate: rate.nightly_rate,
            total_rate: rate.total_rate,
            currency: rate.currency.to_owned(),
            taxes_and_fees: rate.taxes_and_fees,
            // 0 says that no taxes are itemised. A partner would read it as a free stay.
            total_with_taxes: if rate.total_with_taxes == 0.0 {
                rate.total_rate
            } else {
                rate.total_with_taxes
            },
            includes_breakfast: rate.includes_breakfast,
            includes_wifi: rate.includes_wifi,
            board_type: rate.board_type.map_or("", Board::as_str).to_owned(),
            board_name: rate.board_name.to_owned(),
            refundability: rate.refundability.as_str().to_owned(),
            payment_type: rate.payment_type.to_owned(),
            confirmation: rate.confirmation.map_or("", Confirmation::as_str).to_owned(),
            bed_type: rate.bed_type.to_owned(),
            bed_options: all(&rate.bed_options),
            cancel_penalties: all(&rate.cancel_penalties),
            tax_lines: all(&rate.tax_lines),
            due_at_property: rate.due_at_property,
            remarks: texts(&rate.remarks),
            room_indexes: rate.room_indexes.iter().map(|&at| at.into()).collect(),
        }
    }
}

impl From<&BedOption<'_>> for v1::rate::BedOption {
    fn from(bed: &BedOption) -> Self {
        Self {
            rate_id: bed.rate_id.to_owned(),
            description: bed.description.to_owned(),
        }
    }
}

pub(crate) fn all<'a, From, To: std::convert::From<&'a From>>(values: &'a [From]) -> Vec<To> {
    values.iter().map(To::from).collect()
}

pub(crate) fn texts(values: &[&str]) -> Vec<String> {
    values.iter().map(|&text| text.to_owned()).collect()
}

/// Whether the caller may know who a rate or a booking comes from.
pub(crate) fn sees_suppliers(caller: &Principal) -> bool {
    match caller {
        Principal::Partner(_) => false,
        Principal::Portal(user) => user.is_operator(),
        Principal::InternalToken(_) => true,
    }
}
