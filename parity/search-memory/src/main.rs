//! The Rust side of the search memory comparison; see ../README.md.

use std::borrow::Cow;
use std::collections::HashMap;
use std::hint::black_box;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{env, fs};

use abeds_search::answer::Hotel;
use abeds_search::catalogue::{Candidate, Candidates, Catalogue, Image, Property, Room};
use abeds_search::offer::{BedOption, Board, CancelPenalty, Confirmation, Offer, Refundability, TaxLine};
use abeds_search::request::Draft;
use abeds_search::{Answers, Audience, Facets, FxTable, PoolBuilder, Search, SupplierPriority, Text, page};
use jiff::Timestamp;
use jiff::civil::date;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[cfg(feature = "mimalloc")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[cfg(feature = "jemalloc")]
#[global_allocator]
static GLOBAL: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

struct Engine {
    catalogue: Catalogue,
    fx: FxTable,
    priority: SupplierPriority,
    answers: Vec<Vec<u8>>,
}

#[derive(Serialize)]
struct Answer<'a> {
    facets: Facets,
    total: usize,
    properties: &'a [Hotel<'a>],
}

impl Engine {
    fn load(dir: &str) -> Self {
        let answers = (0..)
            .map_while(|i| fs::read(format!("{dir}/answer-{i:02}.snake.json")).ok())
            .collect();
        Self {
            catalogue: catalogue(dir),
            priority: SupplierPriority::default(),
            fx: FxTable::new([("USD", 1.0), ("EUR", 0.9), ("SAR", 3.75), ("AED", 3.67)]),
            answers,
        }
    }

    /// Collects a search's offers, one supplier answer at a time.
    fn answers(&self, states: bool) -> Answers {
        let mut answers = Answers::default();
        let mut n = 0;
        for (call, answer) in self.answers.iter().enumerate() {
            let mut pool = PoolBuilder::new(&self.catalogue.candidates);
            for offer in &serde_json::from_slice::<Vec<SupplierOffer>>(answer).unwrap() {
                let state = if states { state(n) } else { Vec::new() };
                let offer: Offer = offer.into();
                // Further bed options have a state of their own. It is empty here, because the Go
                // side of this comparison registers one per offer.
                let states: [&[u8]; 2] = [&state, &[]];
                pool.add(&offer, &states[..offer.bed_options.len().max(1)]);
                n += 1;
            }
            answers.put(call, 0, pool.finish().into());
        }
        answers
    }

    fn page(&self, answers: &Answers, limit: usize) -> Vec<u8> {
        let draft = Draft {
            checkin: "2027-03-01".to_owned(),
            checkout: "2027-03-04".to_owned(),
            currency: "USD".to_owned(),
            destination: "Dubai".to_owned(),
            ..Default::default()
        };
        let mut request = draft.check(date(2027, 1, 1)).unwrap();
        request.limit = limit;
        let search = Search {
            catalogue: &self.catalogue,
            request: &request,
            fx: &self.fx,
            priority: &self.priority,
            audience: Audience::Operator,
            now: Timestamp::now(),
        };
        let page = page(answers, &search);
        serde_json::to_vec(&Answer {
            facets: page.facets,
            total: page.total,
            properties: &page.hotels,
        })
        .unwrap()
    }
}

fn catalogue(dir: &str) -> Catalogue {
    let content: Content = serde_json::from_slice(&fs::read(format!("{dir}/content.json")).unwrap()).unwrap();
    content.into()
}

/// Stands for one offer's sealed supplier state: 600 bytes, the size the Go service's own
/// registry benchmark uses.
fn state(n: u64) -> Vec<u8> {
    let mut x = (n + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x as u8
    };
    (0..600).map(|_| next()).collect()
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let number = |i: usize| args[i].parse::<usize>().unwrap();
    let (mode, engine) = (args[0].as_str(), Engine::load(&args[1]));
    match mode {
        "output" => {
            fs::write(&args[2], engine.page(&engine.answers(false), usize::MAX)).unwrap();
        }
        "load" => {
            let times = Mutex::new(Vec::new());
            let (start, cpu) = (Instant::now(), cpu_ms());
            let stop = start + Duration::from_secs(number(3) as u64);
            std::thread::scope(|scope| {
                for _ in 0..number(2) {
                    scope.spawn(|| {
                        while Instant::now() < stop {
                            let start = Instant::now();
                            drop(black_box(engine.page(&engine.answers(false), 200)));
                            times.lock().unwrap().push(ms(start));
                        }
                    });
                }
            });
            let mut times = times.into_inner().unwrap();
            times.sort_by(f64::total_cmp);
            let n = times.len();
            println!(
                "{}",
                json!({
                    "mode": mode, "searches": n, "per_second": n as f64 / start.elapsed().as_secs_f64(),
                    "median_ms": times[n / 2], "p95_ms": times[n * 95 / 100], "cpu_ms": (cpu_ms() - cpu) / n as f64,
                })
            );
        }
        // What n searches leave in memory. The next page of a portal search needs the content it
        // read as well; a partner's offers can only be quoted.
        "held" => {
            let held: Vec<_> = (0..number(2))
                .map(|_| (catalogue(&args[1]), engine.answers(true)))
                .collect();
            println!("{}", json!({"mode": mode, "held": black_box(&held).len()}));
        }
        "registered" => {
            let held: Vec<_> = (0..number(2)).map(|_| engine.answers(true)).collect();
            println!("{}", json!({"mode": mode, "held": black_box(&held).len()}));
        }
        _ => panic!("unknown mode {mode}"),
    }
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn cpu_ms() -> f64 {
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
    // SAFETY: getrusage fills the struct and cannot fail for the calling process.
    let usage = unsafe {
        libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr());
        usage.assume_init()
    };
    let ms = |t: libc::timeval| t.tv_sec as f64 * 1000.0 + t.tv_usec as f64 / 1000.0;
    ms(usage.ru_utime) + ms(usage.ru_stime)
}

/// An offer as a supplier's answer states it.
#[derive(Deserialize)]
struct SupplierOffer<'a> {
    #[serde(borrow)]
    supplier_code: Cow<'a, str>,
    #[serde(borrow)]
    property_id: Cow<'a, str>,
    #[serde(borrow)]
    source_room_id: Cow<'a, str>,
    #[serde(borrow)]
    room_name: Cow<'a, str>,
    #[serde(borrow)]
    rate_id: Cow<'a, str>,
    #[serde(borrow)]
    offer_id: Cow<'a, str>,
    refundable: bool,
    #[serde(default, borrow)]
    refundability: Cow<'a, str>,
    total_amount: f64,
    #[serde(borrow)]
    currency: Cow<'a, str>,
    #[serde(borrow)]
    confirmation: Cow<'a, str>,
    #[serde(borrow)]
    board: Cow<'a, str>,
    #[serde(borrow)]
    board_name: Cow<'a, str>,
    #[serde(default, borrow)]
    cancel_penalties: Vec<Penalty<'a>>,
    #[serde(default, borrow)]
    tax_lines: Vec<Tax<'a>>,
    #[serde(default)]
    remarks: Vec<String>,
    #[serde(default, borrow)]
    bed_options: Vec<Bed<'a>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Penalty<'a> {
    #[serde(borrow)]
    start: Cow<'a, str>,
    #[serde(borrow)]
    end: Cow<'a, str>,
    amount: f64,
    percent: f64,
    nights: u32,
    #[serde(borrow)]
    currency: Cow<'a, str>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Tax<'a> {
    #[serde(borrow)]
    kind: Cow<'a, str>,
    #[serde(borrow)]
    name: Cow<'a, str>,
    #[serde(borrow)]
    description: Cow<'a, str>,
    amount: f64,
    #[serde(borrow)]
    currency: Cow<'a, str>,
    included: bool,
    local_amount: f64,
    #[serde(borrow)]
    local_currency: Cow<'a, str>,
    #[serde(rename = "type", borrow)]
    tax_type: Cow<'a, str>,
    #[serde(borrow)]
    category: Cow<'a, str>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Bed<'a> {
    #[serde(rename = "OfferID", borrow)]
    offer_id: Cow<'a, str>,
    #[serde(borrow)]
    description: Cow<'a, str>,
}

impl<'a> From<&'a SupplierOffer<'_>> for Offer<'a> {
    fn from(o: &'a SupplierOffer) -> Self {
        Self {
            supplier_code: &o.supplier_code,
            property_id: &o.property_id,
            source_room_id: &o.source_room_id,
            room_name: &o.room_name,
            rate_id: &o.rate_id,
            offer_id: &o.offer_id,
            refundable: o.refundable,
            refundability: match &*o.refundability {
                "refundable" => Some(Refundability::Refundable),
                "non_refundable" => Some(Refundability::NonRefundable),
                "partially_refundable" => Some(Refundability::PartiallyRefundable),
                _ => None,
            },
            total_amount: o.total_amount,
            currency: &o.currency,
            confirmation: match &*o.confirmation {
                "instant" => Some(Confirmation::Instant),
                "on_request" => Some(Confirmation::OnRequest),
                _ => None,
            },
            board: match &*o.board {
                "RO" => Some(Board::RoomOnly),
                "BB" => Some(Board::Breakfast),
                "HB" => Some(Board::HalfBoard),
                "FB" => Some(Board::FullBoard),
                "AI" => Some(Board::AllInclusive),
                _ => None,
            },
            board_name: &o.board_name,
            expires_at: None,
            cancel_penalties: o
                .cancel_penalties
                .iter()
                .map(|p| CancelPenalty {
                    start: &p.start,
                    end: &p.end,
                    amount: p.amount,
                    percent: p.percent,
                    nights: p.nights,
                    currency: &p.currency,
                })
                .collect(),
            tax_lines: o
                .tax_lines
                .iter()
                .map(|t| TaxLine {
                    kind: &t.kind,
                    name: &t.name,
                    description: &t.description,
                    amount: t.amount,
                    currency: &t.currency,
                    included: t.included,
                    local_amount: t.local_amount,
                    local_currency: &t.local_currency,
                    tax_type: &t.tax_type,
                    category: &t.category,
                })
                .collect(),
            remarks: o.remarks.iter().map(|remark| &**remark).collect(),
            room_indexes: Vec::new(),
            bed_options: o
                .bed_options
                .iter()
                .map(|bed| BedOption {
                    rate_id: &bed.offer_id,
                    description: &bed.description,
                })
                .collect(),
        }
    }
}

/// The catalogue as the Go side writes it.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Content {
    hotels: Vec<GoHotel>,
    members: HashMap<Text, Vec<GoMember>>,
    content_of: HashMap<Text, Text>,
    properties: HashMap<Text, GoProperty>,
    rooms: HashMap<Text, GoRoom>,
}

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

#[derive(Deserialize)]
struct GoMember {
    #[serde(rename = "HotelID")]
    hotel_id: Text,
    #[serde(rename = "PropertyID")]
    property_id: Text,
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
    amenity_names: Vec<Text>,
    images: Vec<Image>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct GoRoom {
    name: Text,
    room_category: Text,
    bed_summary: Text,
    max_occupancy: u32,
    view_type: Text,
    tags: Vec<Text>,
    amenity_names: Vec<Text>,
}

impl From<Content> for Catalogue {
    fn from(content: Content) -> Self {
        let places: HashMap<Text, u32> = content.hotels.iter().map(|h| h.hotel_id.clone()).zip(0..).collect();
        let members = content.members.into_values().flatten();
        let hotels = content.hotels.into_iter().map(|h| Candidate {
            hotel_id: h.hotel_id,
            name: h.name,
            city: h.city,
            country_code: h.country_code,
            latitude: h.latitude,
            longitude: h.longitude,
            star_rating: h.star_rating,
        });
        Self {
            candidates: Arc::new(Candidates {
                hotels: hotels.collect(),
                hotel_of: members.map(|m| (m.property_id, places[&m.hotel_id])).collect(),
                fallback_of: content.content_of.into_iter().collect(),
            }),
            properties: content
                .properties
                .into_iter()
                .map(|(id, p)| {
                    (
                        id,
                        Property {
                            property_id: p.property_id,
                            name: p.name,
                            category_name: p.category_name,
                            address: p.address,
                            city: p.city,
                            country_code: p.country_code,
                            latitude: p.latitude,
                            longitude: p.longitude,
                            star: p.star,
                            amenity_names: p.amenity_names,
                            images: p.images,
                        },
                    )
                })
                .collect(),
            rooms: content
                .rooms
                .into_iter()
                .map(|(id, r)| {
                    (
                        id,
                        Room {
                            property_id: Text::default(),
                            name: r.name,
                            category: r.room_category,
                            bed_summary: r.bed_summary,
                            max_occupancy: r.max_occupancy,
                            view_type: r.view_type,
                            tags: r.tags,
                            amenity_names: r.amenity_names,
                        },
                    )
                })
                .collect(),
            canonical_room_of: Default::default(),
        }
    }
}
