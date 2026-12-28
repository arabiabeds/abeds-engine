//! `abeds.v1.SearchService`: the search of both REST routes in one, as a single answer or as a
//! stream.
//!
//! It takes every kind of place and shows all rates unless the request asks for the best ones only,
//! where the REST routes of v1 always do that.

use std::sync::Arc;

use abeds_auth::{Clients, Module};
use abeds_foundation::error::ApiError;
use abeds_foundation::json;
use abeds_search::answer::{Amenity, Hotel, RatePlan, Room};
use abeds_search::catalogue::Image;
use abeds_search::facets::{Count, Range};
use abeds_search::offer::{BedOption, Board, CancelPenalty, TaxLine};
use abeds_search::request::{Draft, DraftFilters, DraftGeo, DraftRoom};
use abeds_search::{Answer, Changes, Facets, Revision, SentPage};
use abeds_sessionlog::Kind;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_stream::wrappers::ReceiverStream;
use tonic::codec::CompressionEncoding::Gzip;
use tonic::service::interceptor::InterceptedService;
use tonic::{Request, Response, Status, async_trait};

use super::{Call, Calls, Gate, MAX_MESSAGE, Reply, status};
use crate::pb;
use crate::pb::search_service_server::{SearchService, SearchServiceServer};
use crate::search::{Revisions, Searches, Sending, Stopped, all, texts, took_too_long};
use crate::session::Sessions;

pub struct Service {
    searches: Arc<Searches>,
    calls: Calls,
}

pub fn service(
    searches: Arc<Searches>,
    clients: &Arc<Clients>,
    sessions: &Sessions,
) -> InterceptedService<SearchServiceServer<Service>, Gate> {
    let calls = Calls(sessions.clone());
    let service = SearchServiceServer::new(Service { searches, calls })
        .max_decoding_message_size(MAX_MESSAGE)
        .max_encoding_message_size(MAX_MESSAGE)
        .accept_compressed(Gzip)
        .send_compressed(Gzip);
    InterceptedService::new(service, Gate::new(clients, Some(Module::Search)))
}

#[async_trait]
impl SearchService for Service {
    type SearchStreamStream = ReceiverStream<Result<pb::SearchStreamEvent, Status>>;

    async fn search(&self, request: Request<pb::SearchRequest>) -> Result<Response<pb::SearchResponse>, Status> {
        let searches = &self.searches;
        let search = async |call: Call<pb::SearchRequest>, _| {
            let now = (searches.clock)();
            let request = Draft::from(call.message).check(today(now))?;
            let search = searches
                .service
                .search(searches.seeker(&call.caller, call.recorder), request, now);
            let outcome = timeout(searches.ceiling, search).await;
            let outcome = outcome.map_err(|_| took_too_long())??;
            let answer = pb::SearchResponse::from(&outcome.answer().await);
            let log = json::to_vec(&answer).unwrap_or_default();
            Ok(Reply::Whole { answer, log })
        };
        let name = "abeds.v1.SearchService/Search";
        self.calls.run(name, Kind::Shopping, request, search).await
    }

    /// Fails like [`search`](Self::search) until the first event is there.
    async fn search_stream(
        &self,
        request: Request<pb::SearchRequest>,
    ) -> Result<Response<Self::SearchStreamStream>, Status> {
        let searches = &self.searches;
        let search = async |call: Call<pb::SearchRequest>, end: super::End| {
            let now = (searches.clock)();
            let request = Draft::from(call.message).check(today(now))?;
            let mut revisions = Revisions::start(searches, searches.seeker(&call.caller, call.recorder), request, now);
            let first = revisions.next().await?;

            let (events, stream) = mpsc::channel(1);
            tokio::spawn(async move {
                let mut sending = Sending::new(events);
                let event =
                    |revision: &Revision, answer: &Answer, page: &mut SentPage| Ok(Ok(event(revision, answer, page)));
                let log = |answer: &Answer| json::to_vec(&pb::SearchResponse::from(answer)).unwrap_or_default();
                match sending.send_all(first, revisions, event, log).await {
                    Ok(answer) => end.answered(Ok(answer)).await,
                    Err(Stopped::ClientLeft) => end.client_left().await,
                    Err(Stopped::Failed(error)) => {
                        sending.fail(Err(status(error.clone()))).await;
                        end.answered(Err(error)).await;
                    }
                }
            });
            Ok::<_, ApiError>(Reply::Streamed(ReceiverStream::new(stream)))
        };
        let name = "abeds.v1.SearchService/SearchStream";
        self.calls.run(name, Kind::Shopping, request, search).await
    }
}

fn today(now: Timestamp) -> jiff::civil::Date {
    now.to_zoned_datetime(TimeZone::UTC).date()
}

impl From<pb::SearchRequest> for Draft {
    fn from(request: pb::SearchRequest) -> Self {
        let ages = |ages: Vec<i32>| ages.into_iter().map(i64::from).collect();
        let filters = request.filters.unwrap_or_default();
        Self {
            checkin: request.checkin,
            checkout: request.checkout,
            occupancy: request.occupancy.into(),
            children_ages: ages(request.children_ages),
            rooms: request.rooms.into(),
            occupancies: request
                .occupancies
                .into_iter()
                .map(|room| DraftRoom {
                    adults: room.adults.into(),
                    children_ages: ages(room.children_ages),
                })
                .collect(),
            currency: request.currency,
            nationality: request.nationality,
            destination: request.destination,
            region_id: request.region_id,
            property_ids: request.property_ids,
            // A number that is missing in a message is a 0, and is judged as one.
            geo: request.geo.map(|geo| DraftGeo {
                latitude: Some(geo.latitude),
                longitude: Some(geo.longitude),
                radius_km: Some(geo.radius_km),
            }),
            bbox: None,
            filters: DraftFilters {
                price_min: filters.price_min,
                price_max: filters.price_max,
                star_min: filters.star_min,
                star_max: filters.star_max,
                category: filters.category,
                amenities: filters.amenities,
                themes: filters.themes,
                tags: filters.tags,
                room_tags: filters.room_tags,
                refundable_only: filters.refundable_only.unwrap_or_default(),
                breakfast_included: filters.breakfast_included.unwrap_or_default(),
                board_types: filters.board_types,
                refundability: filters.refundability,
                suppliers: Vec::new(),
                country_code: filters.country_code,
                city: filters.city,
                name_contains: filters.name_contains,
            },
            sort: request.sort,
            limit: request.limit.into(),
            offset: request.offset.into(),
            show_best_rate_only: request.show_best_rate_only,
            organization_id: 0,
        }
    }
}

/// The event that takes a client from the page it has to this one.
fn event(revision: &Revision, answer: &Answer, page: &mut SentPage) -> pb::SearchStreamEvent {
    let Changes { hotels, removed, order } = page.send(&answer.properties);
    pb::SearchStreamEvent {
        revision: revision.number as i32,
        complete: revision.is_complete,
        partial_results: answer.partial_results,
        properties: hotels.into_iter().map(Into::into).collect(),
        removed_property_ids: removed.iter().map(|id| id.to_string()).collect(),
        ordered_property_ids: texts(&order),
        summary: revision.is_complete.then(|| head(answer)),
        suppliers_total: revision.suppliers_total as i32,
        suppliers_answered: revision.suppliers_answered as i32,
        total_matched: answer.total_matched as i32,
    }
}

/// The answer without its hotels.
fn head(answer: &Answer) -> pb::SearchResponse {
    pb::SearchResponse {
        status: answer.status.to_owned(),
        execution_time_ms: answer.execution_time_ms as i64,
        checkin_date: answer.checkin_date.clone(),
        checkout_date: answer.checkout_date.clone(),
        nights: answer.nights as i32,
        currency: answer.currency.to_owned(),
        occupancy: answer.occupancy as i32,
        total_matched: answer.total_matched as i32,
        returned: answer.returned as i32,
        limit: answer.limit as i32,
        offset: answer.offset as i32,
        sort: answer.sort.to_owned(),
        resolved_destination: Some(pb::ResolvedDestination {
            kind: answer.resolved_destination.kind.to_string(),
            label: answer.resolved_destination.label.to_string(),
            region_id: answer.resolved_destination.region_id.to_string(),
        }),
        facets: Some((&answer.facets).into()),
        candidate_set: Some(pb::CandidateSet {
            examined: answer.candidate_set.examined as i32,
            cap: answer.candidate_set.cap as i32,
            truncated: answer.candidate_set.truncated,
        }),
        properties: Vec::new(),
        partial_results: answer.partial_results,
        occupancies: answer
            .occupancies
            .iter()
            .map(|room| pb::RoomOccupancy {
                adults: room.adults as i32,
                children_ages: room.children_ages.iter().map(|&age| age as i32).collect(),
            })
            .collect(),
    }
}

impl From<&Answer<'_>> for pb::SearchResponse {
    fn from(answer: &Answer) -> Self {
        Self {
            properties: all(&answer.properties),
            ..head(answer)
        }
    }
}

impl From<&Facets> for pb::Facets {
    fn from(facets: &Facets) -> Self {
        Self {
            amenities: all(&facets.amenities),
            themes: all(&facets.themes),
            tags: all(&facets.tags),
            categories: all(&facets.categories),
            room_tags: all(&facets.room_tags),
            price: Some(facets.price.into()),
            star: Some(facets.star.into()),
            board_types: all(&facets.board_types),
            refundability: all(&facets.refundability),
        }
    }
}

impl From<&Count> for pb::FacetValue {
    fn from(count: &Count) -> Self {
        Self {
            value: count.value.clone(),
            count: count.count as i64,
        }
    }
}

impl From<Range> for pb::FacetRange {
    fn from(Range { min, max }: Range) -> Self {
        Self { min, max }
    }
}

impl From<&Hotel<'_>> for pb::PropertyAvailability {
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
            latitude: hotel.latitude.unwrap_or_default(),
            longitude: hotel.longitude.unwrap_or_default(),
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

impl From<&Room<'_>> for pb::RoomAvailability {
    fn from(room: &Room) -> Self {
        Self {
            room_id: room.room_id.to_owned(),
            name: room.name.to_owned(),
            bed_summary: room.bed_summary.to_owned(),
            max_occupancy: room.max_occupancy as i32,
            room_category: room.room_category.to_owned(),
            images: all(room.images),
            amenities: all(&room.amenities),
            tags: texts(&room.tags),
            rates: all(&room.rates),
        }
    }
}

impl From<&RatePlan<'_>> for pb::RatePlan {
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
            total_with_taxes: rate.total_with_taxes,
            includes_breakfast: rate.includes_breakfast,
            includes_wifi: rate.includes_wifi,
            board_type: rate.board_type.map_or("", Board::as_str).to_owned(),
            payment_type: rate.payment_type.to_owned(),
            supplier_currency: rate.supplier_currency.to_owned(),
            supplier_total_rate: rate.supplier_total_rate,
            offer_id: rate.offer_id.to_owned(),
            board_name: rate.board_name.to_owned(),
            refundability: rate.refundability.as_str().to_owned(),
            cancel_penalties: all(&rate.cancel_penalties),
            tax_lines: all(&rate.tax_lines),
            due_at_property: rate.due_at_property,
            remarks: texts(&rate.remarks),
            room_indexes: rate.room_indexes.iter().map(|&at| at.into()).collect(),
            bed_type: rate.bed_type.to_owned(),
            bed_options: all(&rate.bed_options),
        }
    }
}

impl From<&BedOption<'_>> for pb::BedOption {
    fn from(bed: &BedOption) -> Self {
        Self {
            rate_id: bed.rate_id.to_owned(),
            description: bed.description.to_owned(),
        }
    }
}

impl From<&CancelPenalty<'_>> for pb::CancelPenalty {
    fn from(penalty: &CancelPenalty) -> Self {
        Self {
            start: penalty.start.to_owned(),
            end: penalty.end.to_owned(),
            amount: penalty.amount,
            percent: penalty.percent,
            nights: penalty.nights as i32,
            currency: penalty.currency.to_owned(),
        }
    }
}

impl From<&TaxLine<'_>> for pb::TaxLine {
    fn from(line: &TaxLine) -> Self {
        Self {
            kind: line.kind.to_owned(),
            name: line.name.to_owned(),
            description: line.description.to_owned(),
            amount: line.amount,
            currency: line.currency.to_owned(),
            included: line.included,
            local_amount: line.local_amount,
            local_currency: line.local_currency.to_owned(),
            r#type: line.tax_type.to_owned(),
            category: line.category.to_owned(),
        }
    }
}

impl From<&Amenity<'_>> for pb::Amenity {
    fn from(amenity: &Amenity) -> Self {
        Self {
            code: amenity.code.to_owned(),
            name: amenity.name.to_owned(),
            icon: amenity.icon.to_owned(),
        }
    }
}

impl From<&Image> for pb::Image {
    fn from(image: &Image) -> Self {
        Self {
            url: image.url.to_string(),
            caption: image.caption.to_string(),
            hero: image.hero,
            category: image.category.to_string(),
        }
    }
}
