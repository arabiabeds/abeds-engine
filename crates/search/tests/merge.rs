//! Generated searches from the supplier answers to the whole page, compared with the Go service: see
//! `parity/goldens/search`.

mod golden;

use std::collections::HashMap;
use std::sync::Arc;

use abeds_search::act_as::ActingAs;
use abeds_search::answer::Hotel;
use abeds_search::catalogue::{Candidate, Candidates, Image, Property, Room};
use abeds_search::offer::{BedOption, Board, CancelPenalty, Confirmation, Offer, Refundability, TaxLine};
use abeds_search::request::{Draft, Request};
use abeds_search::{
    Answers, Audience, Catalogue, FxTable, Page, Pool, PoolBuilder, Search, SentPage, SupplierPriority, Text, page,
};
use jiff::Timestamp;
use jiff::civil::date;
use serde::Deserialize;
use serde_json::{Value, json};

#[test]
fn every_page_equals_the_go_service_s() {
    let mut found = Vec::new();
    for (at, scene) in golden::lines::<Scene>("merge.jsonl.gz").iter().enumerate() {
        let ready = scene.prepare();
        let answers = scene.collect(&ready);
        for case in &scene.requests {
            let mut request = read(&case.request);
            for (name, bound) in &case.odd_bounds {
                let filters = &mut request.filters;
                let filter = match name.as_str() {
                    "price_min" => &mut filters.price_min,
                    "price_max" => &mut filters.price_max,
                    "star_min" => &mut filters.star_min,
                    "star_max" => &mut filters.star_max,
                    other => panic!("{other}"),
                };
                *filter = Some(bound.parse().unwrap());
            }
            let audience = match case.reader.as_str() {
                "partner" => Audience::Partner,
                reader => Audience::of_portal_user(reader == "operator", &request),
            };
            let is_acting = case.client_rates.is_some();
            request.best_rate_only |= is_acting;
            let page = page(&answers, &ready.search(&request, audience));
            let mut rust = json!({
                "facets": page.facets,
                "total": page.total,
                "has_unknown_currency": page.has_unknown_currency,
                "hotels": page.hotels,
            });
            let mut go = case.answer.clone();
            if let Some(rates) = &case.client_rates {
                go["rates"] = rates.clone();
                let acting =
                    serde_json::to_value(ActingAs::client(7, "A client", &request.currency, &page.hotels)).unwrap();
                rust["rates"] = acting.get("rates").cloned().unwrap_or(json!({}));
            }
            let label = |difference| {
                let Case {
                    request,
                    reader,
                    odd_bounds,
                    ..
                } = case;
                format!("scene {at} as {reader} {request} {odd_bounds:?}: {difference}")
            };
            found.extend(golden::differences(&go, &rust).into_iter().map(label));
        }
    }
    golden::assert_none(&found);
}

/// Plays the supplier answers one by one and checks what is sent, as well as that a client which
/// applies it has the page.
#[test]
fn a_stream_sends_the_same_changes_as_the_go_service() {
    let mut found = Vec::new();
    for (at, scene) in golden::lines::<Scene>("merge.jsonl.gz").iter().enumerate() {
        let ready = scene.prepare();
        let request = read(&scene.stream.request);
        let search = ready.search(&request, Audience::of_portal_user(true, &request));
        let (mut answers, mut sent, mut client) = (Answers::default(), SentPage::default(), HashMap::new());
        let mut steps = scene.stream.steps.iter().peekable();
        for (n, answer) in scene.answers.iter().enumerate() {
            let changed = answer.put_into(&mut answers, &ready);
            assert_eq!(changed, answer.changed, "scene {at}, answer {n}");
            let Some(step) = steps.next_if(|step| step.answers == n + 1) else {
                continue;
            };
            let page = page(&answers, &search);
            assert_eq!(page.total, step.total, "scene {at}, answer {n}");
            let Some(go_order) = &step.order else { continue };
            let changes = sent.send(&page.hotels);
            let rust = json!({ "hotels": changes.hotels, "removed": changes.removed, "order": changes.order });
            let go = json!({ "hotels": step.hotels, "removed": step.removed, "order": go_order });
            let label = |difference| format!("scene {at}, answer {n}: {difference}");
            found.extend(golden::differences(&go, &rust).into_iter().map(label));

            for id in &changes.removed {
                client.remove(&**id);
            }
            let json = |hotel: &Hotel| serde_json::to_string(hotel).unwrap();
            let changed = changes.hotels.iter();
            client.extend(changed.map(|hotel| (hotel.property_id.to_owned(), json(hotel))));
            let shown: Vec<_> = changes.order.iter().map(|id| client[*id].clone()).collect();
            assert_eq!(shown, page.hotels.iter().map(json).collect::<Vec<_>>());
            assert_eq!(client.len(), page.hotels.len());
        }
        assert!(steps.next().is_none());
    }
    golden::assert_none(&found);
}

/// A quote finds every offer and every bed option a page shows, with the state it was given.
#[test]
fn every_shown_id_is_found() {
    let mut beds = 0;
    for scene in golden::lines::<Scene>("merge.jsonl.gz") {
        let ready = scene.prepare();
        let answers = scene.collect(&ready);
        let request = read(&scene.stream.request);
        let page: Page = page(&answers, &ready.search(&request, Audience::Operator));
        let rooms = page.hotels.iter().flat_map(|hotel| &hotel.rooms);
        for rate in rooms
            .flat_map(|room| &room.rates)
            .filter(|rate| !rate.offer_id.is_empty())
        {
            let own = [BedOption {
                rate_id: rate.offer_id,
                description: "",
            }];
            let options = if rate.bed_options.is_empty() {
                &own[..]
            } else {
                &rate.bed_options
            };
            for (bed, option) in options.iter().enumerate() {
                let found = answers.find(option.rate_id).unwrap();
                assert_eq!((found.offer.offer_id, found.bed), (rate.offer_id, bed));
                assert_eq!(found.state, state(option.rate_id));
                beds += bed;
            }
        }
        assert!(answers.find("of_stray").is_none());
    }
    assert!(beds > 100, "{beds}");
}

/// The state an offer or bed is registered with here.
fn state(id: &str) -> Vec<u8> {
    format!("state of {id}").into_bytes()
}

fn read(request: &str) -> Request {
    let draft = Draft::from_json(request.as_bytes()).unwrap();
    draft.check(date(2026, 12, 24)).unwrap()
}

#[derive(Deserialize)]
struct Scene {
    hotels: Vec<GoHotel>,
    properties: Option<Vec<GoProperty>>,
    members: HashMap<Text, Text>,
    fallbacks: HashMap<Text, Text>,
    rooms: Option<Vec<GoRoom>>,
    canonical_rooms: HashMap<Text, Text>,
    fx: HashMap<String, f64>,
    priority: HashMap<String, i32>,
    /// In the order in which the supplier calls ended.
    answers: Vec<GoAnswer>,
    requests: Vec<Case>,
    stream: Stream,
}

#[derive(Deserialize)]
struct Case {
    request: String,
    reader: String,
    /// Bounds of filters that are no number or endless. JSON has no such values, so they are apart.
    #[serde(default)]
    odd_bounds: HashMap<String, String>,
    answer: Value,
    /// Set for an operator who searches as a client.
    client_rates: Option<Value>,
}

#[derive(Deserialize)]
struct Stream {
    request: String,
    steps: Vec<Step>,
}

/// One page of a stream. It is made after the first `answers` answers and sent when it has an order.
#[derive(Deserialize)]
struct Step {
    answers: usize,
    total: usize,
    #[serde(default)]
    hotels: Value,
    #[serde(default)]
    removed: Value,
    order: Option<Value>,
}

struct Ready {
    catalogue: Catalogue,
    fx: FxTable,
    priority: SupplierPriority,
}

impl Ready {
    fn search<'a>(&'a self, request: &'a Request, audience: Audience) -> Search<'a> {
        Search {
            catalogue: &self.catalogue,
            request,
            fx: &self.fx,
            priority: &self.priority,
            audience,
            // Every window starts far before or after this moment.
            now: "2026-12-24T12:00:00Z".parse::<Timestamp>().unwrap(),
        }
    }
}

impl Scene {
    fn prepare(&self) -> Ready {
        let places: HashMap<&Text, u32> = self.hotels.iter().map(|hotel| &hotel.hotel_id).zip(0..).collect();
        let properties = self.properties.iter().flatten();
        let rooms = self.rooms.iter().flatten();
        Ready {
            catalogue: Catalogue {
                candidates: Arc::new(Candidates {
                    hotels: self.hotels.iter().map(GoHotel::to_candidate).collect(),
                    hotel_of: self
                        .members
                        .iter()
                        .map(|(property, hotel)| (property.clone(), places[hotel]))
                        .collect(),
                    fallback_of: self.fallbacks.clone().into_iter().collect(),
                }),
                properties: properties
                    .map(|row| (row.property_id.clone(), row.to_property()))
                    .collect(),
                rooms: rooms.map(|row| (row.room_id.clone(), row.to_room())).collect(),
                canonical_room_of: self.canonical_rooms.clone().into_iter().collect(),
            },
            fx: FxTable::new(self.fx.iter().map(|(code, rate)| (code.as_str(), *rate))),
            priority: SupplierPriority::new(self.priority.iter().map(|(code, rank)| (code.as_str(), *rank))),
        }
    }

    fn collect(&self, ready: &Ready) -> Answers {
        let mut answers = Answers::default();
        for answer in &self.answers {
            answer.put_into(&mut answers, ready);
        }
        answers
    }
}

#[derive(Deserialize)]
struct GoAnswer {
    call: usize,
    tier: usize,
    failed: bool,
    offers: Vec<GoOffer>,
    /// Whether the offers of the search are other ones after it.
    changed: bool,
}

impl GoAnswer {
    fn put_into(&self, answers: &mut Answers, ready: &Ready) -> bool {
        !self.failed && answers.put(self.call, self.tier, self.pool(&ready.catalogue.candidates).into())
    }

    fn pool(&self, candidates: &Candidates) -> Pool {
        let mut pool = PoolBuilder::new(candidates);
        for offer in &self.offers {
            let mut states = vec![state(&offer.offer_id)];
            states.extend(offer.bed_options.iter().skip(1).map(|bed| state(&bed.rate_id)));
            let states: Vec<&[u8]> = states.iter().map(Vec::as_slice).collect();
            pool.add(&offer.to_offer(), &states);
        }
        pool.finish()
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct GoOffer {
    supplier_code: String,
    property_id: String,
    source_room_id: String,
    room_name: String,
    rate_id: String,
    offer_id: String,
    refundable: bool,
    refundability: String,
    total_amount: f64,
    currency: String,
    confirmation: String,
    board: String,
    board_name: String,
    cancel_penalties: Vec<GoPenalty>,
    tax_lines: Vec<GoTaxLine>,
    remarks: Vec<String>,
    room_indexes: Vec<u8>,
    bed_options: Vec<GoBed>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct GoPenalty {
    start: String,
    end: String,
    amount: f64,
    percent: f64,
    nights: u32,
    currency: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct GoTaxLine {
    kind: String,
    name: String,
    description: String,
    amount: f64,
    currency: String,
    included: bool,
    local_amount: f64,
    local_currency: String,
    r#type: String,
    category: String,
}

#[derive(Deserialize)]
struct GoBed {
    rate_id: String,
    description: String,
}

impl GoOffer {
    fn to_offer(&self) -> Offer<'_> {
        let penalties = self.cancel_penalties.iter().map(|p| CancelPenalty {
            start: &p.start,
            end: &p.end,
            amount: p.amount,
            percent: p.percent,
            nights: p.nights,
            currency: &p.currency,
        });
        let tax_lines = self.tax_lines.iter().map(|line| TaxLine {
            kind: &line.kind,
            name: &line.name,
            description: &line.description,
            amount: line.amount,
            currency: &line.currency,
            included: line.included,
            local_amount: line.local_amount,
            local_currency: &line.local_currency,
            tax_type: &line.r#type,
            category: &line.category,
        });
        let beds = self.bed_options.iter().map(|bed| BedOption {
            rate_id: &bed.rate_id,
            description: &bed.description,
        });
        Offer {
            supplier_code: &self.supplier_code,
            property_id: &self.property_id,
            source_room_id: &self.source_room_id,
            room_name: &self.room_name,
            rate_id: &self.rate_id,
            offer_id: &self.offer_id,
            refundable: self.refundable,
            refundability: match self.refundability.as_str() {
                "refundable" => Some(Refundability::Refundable),
                "non_refundable" => Some(Refundability::NonRefundable),
                "partially_refundable" => Some(Refundability::PartiallyRefundable),
                _ => None,
            },
            total_amount: self.total_amount,
            currency: &self.currency,
            confirmation: match self.confirmation.as_str() {
                "instant" => Some(Confirmation::Instant),
                "on_request" => Some(Confirmation::OnRequest),
                _ => None,
            },
            board: Board::from_code(&self.board),
            board_name: &self.board_name,
            expires_at: None,
            cancel_penalties: penalties.collect(),
            tax_lines: tax_lines.collect(),
            remarks: self.remarks.iter().map(String::as_str).collect(),
            room_indexes: self.room_indexes.clone(),
            bed_options: beds.collect(),
        }
    }
}

/// Go's rows have no JSON names of their own, so these are its field names.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct GoHotel {
    #[serde(rename = "HotelID")]
    hotel_id: Text,
    name: Text,
    city: Text,
    country_code: Text,
    latitude: f64,
    longitude: f64,
    star_rating: f64,
}

impl GoHotel {
    fn to_candidate(&self) -> Candidate {
        Candidate {
            hotel_id: self.hotel_id.clone(),
            name: self.name.clone(),
            city: self.city.clone(),
            country_code: self.country_code.clone(),
            latitude: self.latitude,
            longitude: self.longitude,
            star_rating: self.star_rating,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct GoProperty {
    #[serde(rename = "PropertyID")]
    property_id: Text,
    name: Text,
    category_name: Text,
    address: Text,
    city: Text,
    country_code: Text,
    latitude: Option<f64>,
    longitude: Option<f64>,
    star: Option<f64>,
    amenity_names: Option<Vec<Text>>,
    images: Option<Vec<Image>>,
}

impl GoProperty {
    fn to_property(&self) -> Property {
        Property {
            property_id: self.property_id.clone(),
            name: self.name.clone(),
            category_name: self.category_name.clone(),
            address: self.address.clone(),
            city: self.city.clone(),
            country_code: self.country_code.clone(),
            latitude: self.latitude,
            longitude: self.longitude,
            star: self.star,
            amenity_names: self.amenity_names.clone().unwrap_or_default(),
            // No more are read for a search.
            images: self.images.iter().flatten().take(6).cloned().collect(),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct GoRoom {
    #[serde(rename = "RoomID")]
    room_id: Text,
    name: Text,
    room_category: Text,
    bed_summary: Text,
    max_occupancy: u32,
    view_type: Text,
    tags: Option<Vec<Text>>,
    amenity_names: Option<Vec<Text>>,
}

impl GoRoom {
    fn to_room(&self) -> Room {
        Room {
            name: self.name.clone(),
            category: self.room_category.clone(),
            bed_summary: self.bed_summary.clone(),
            max_occupancy: self.max_occupancy,
            view_type: self.view_type.clone(),
            tags: self.tags.clone().unwrap_or_default(),
            amenity_names: self.amenity_names.clone().unwrap_or_default(),
            // The recorded offers already have our name of the room where the Go service takes it.
            property_id: Text::default(),
        }
    }
}
