//! Compares what an agency sees of generated hotels with the Go service.

use std::io::{BufRead as _, BufReader};

use abeds_db::retail_agencies::Level;
use abeds_foundation::decode::decode;
use abeds_foundation::json;
use abeds_search::offer::{self, CancelPenalty, TaxLine};
use abeds_search::{TaxLabel, TaxText};
use flate2::read::GzDecoder;
use serde::Deserialize;
use serde_json::Value;
use serde_json::value::RawValue;

use super::super::input::SearchInput;
use super::*;

/// The mapping of the suppliers' tax names, as the Go service writes it.
#[derive(Deserialize)]
struct Table {
    types: Value,
    suppliers: Value,
}

#[derive(Deserialize)]
struct Case {
    now: Timestamp,
    chain: Vec<Option<f64>>,
    default_markup: f64,
    buffer_hours: i64,
    nights: u32,
    input: Box<RawValue>,
    reference: Option<(f64, f64)>,
    hotels: Vec<Found>,
    expected: String,
}

#[derive(Deserialize)]
struct Found {
    id: String,
    content: String,
    name: String,
    star: f64,
    latitude: Option<f64>,
    longitude: Option<f64>,
    rooms: Option<Vec<FoundRoom>>,
}

#[derive(Deserialize)]
struct FoundRoom {
    id: String,
    name: String,
    plans: Option<Vec<Plan>>,
}

#[derive(Deserialize)]
struct Plan {
    offer_id: String,
    supplier: String,
    property: String,
    total: f64,
    currency: String,
    supplier_total: f64,
    supplier_currency: String,
    refundable: bool,
    refundability: String,
    deadline: String,
    penalties: Option<Vec<Penalty>>,
    board: String,
    confirmation: String,
    taxes: Option<Vec<Line>>,
    bed_type: String,
    beds: Option<Vec<String>>,
    room_indexes: Option<Vec<u8>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Penalty {
    start: String,
    end: String,
    amount: f64,
    percent: f64,
    nights: u32,
    currency: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Line {
    kind: String,
    name: String,
    description: String,
    amount: f64,
    currency: String,
    included: bool,
    local_amount: f64,
    local_currency: String,
}

impl Table {
    fn labels(&self) -> TaxLabels {
        let mut labels = TaxLabels::default();
        for (supplier, entry) in self.suppliers.as_object().unwrap() {
            if let Some(notice) = entry["notice"].as_str() {
                labels.insert_notice(supplier, notice);
            }
            for (name, code) in entry["names"].as_object().unwrap() {
                let code = code.as_str().unwrap();
                let text = |field: &str| self.types[code][field].as_str().unwrap().into();
                let label = TaxLabel {
                    tax_type: code.into(),
                    category: text("category"),
                    text: TaxText {
                        en: text("en"),
                        tr: text("tr"),
                    },
                };
                labels.insert(supplier, name, label);
            }
        }
        labels
    }
}

impl Found {
    fn hotel(&self) -> answer::Hotel<'_> {
        let mut hotel = answer::Hotel::default();
        hotel.property_id = &self.id;
        hotel.content_property_id = &self.content;
        hotel.name = &self.name;
        hotel.star_rating = self.star;
        (hotel.latitude, hotel.longitude) = (self.latitude, self.longitude);
        (hotel.address, hotel.city, hotel.country_code) = ("Street 1", "Riyadh", "SA");
        hotel.image_url = "https://example.com/1.jpg";
        hotel.rooms = self.rooms.iter().flatten().map(FoundRoom::room).collect();
        hotel
    }
}

impl FoundRoom {
    fn room(&self) -> answer::Room<'_> {
        answer::Room {
            room_id: &self.id,
            name: &self.name,
            supplier_code: "",
            suppliers: Vec::new(),
            bed_summary: "",
            max_occupancy: 2,
            room_category: "",
            images: &[],
            amenities: Vec::new(),
            tags: Vec::new(),
            rates: self.plans.iter().flatten().map(Plan::plan).collect(),
        }
    }
}

impl Penalty {
    fn window(&self) -> CancelPenalty<'_> {
        CancelPenalty {
            start: &self.start,
            end: &self.end,
            amount: self.amount,
            percent: self.percent,
            nights: self.nights,
            currency: &self.currency,
        }
    }
}

impl Line {
    fn line(&self) -> TaxLine<'_> {
        TaxLine {
            kind: &self.kind,
            name: &self.name,
            description: &self.description,
            amount: self.amount,
            currency: &self.currency,
            included: self.included,
            local_amount: self.local_amount,
            local_currency: &self.local_currency,
            tax_type: "",
            category: "",
        }
    }
}

impl Plan {
    fn plan<'a>(&'a self) -> RatePlan<'a> {
        let bed = |(at, id): (usize, &'a String)| offer::BedOption {
            rate_id: id,
            description: ["Bed 0", "Bed 1", "Bed 2"][at],
        };
        let stated = [
            Refundability::Refundable,
            Refundability::NonRefundable,
            Refundability::PartiallyRefundable,
        ];
        let stated = stated.into_iter().find(|value| value.as_str() == self.refundability);
        RatePlan {
            rate_id: "",
            offer_id: &self.offer_id,
            name: "",
            supplier_code: "",
            refundable: self.refundable,
            cancellation_policy: "".into(),
            cancel_deadline: self.deadline.as_str().into(),
            nightly_rate: 0.0,
            total_rate: self.total,
            currency: &self.currency,
            supplier_currency: &self.supplier_currency,
            supplier_total_rate: self.supplier_total,
            taxes_and_fees: 0.0,
            total_with_taxes: 0.0,
            includes_breakfast: false,
            includes_wifi: false,
            board_type: Board::ALL.into_iter().find(|board| board.as_str() == self.board),
            board_name: "Board & more",
            refundability: stated.unwrap_or(Refundability::of(self.refundable)),
            cancel_penalties: self.penalties.iter().flatten().map(Penalty::window).collect(),
            payment_type: "",
            confirmation: [Confirmation::Instant, Confirmation::OnRequest]
                .into_iter()
                .find(|value| value.as_str() == self.confirmation),
            tax_lines: self.taxes.iter().flatten().map(Line::line).collect(),
            due_at_property: 0.0,
            remarks: Vec::new(),
            bed_type: &self.bed_type,
            bed_options: self.beds.iter().flatten().enumerate().map(bed).collect(),
            room_indexes: self.room_indexes.clone().unwrap_or_default(),
            member_supplier: &self.supplier,
            property_id: &self.property,
        }
    }
}

impl Case {
    fn view(&self) -> View {
        let mut input: SearchInput = decode(self.input.get().as_bytes()).unwrap();
        let level = |commission_percent: &Option<f64>| Level {
            agency_id: 1,
            name: String::new(),
            commission_percent: *commission_percent,
        };
        let path: Vec<Level> = self.chain.iter().map(level).collect();
        let wishes = input.check("USD").unwrap();
        View {
            chain: Chain::new(&path, self.default_markup),
            cancel_buffer: SignedDuration::from_hours(self.buffer_hours),
            wishes,
            checkin: input.checkin.parse().unwrap(),
            checkout: input.checkout.parse().unwrap(),
            nights: self.nights,
            currency: input.currency.clone(),
            party: input.occupancies.clone(),
            is_for_one_hotel: input.is_for_one_hotel(),
            reference: self.reference.map(|position| Reference {
                hotel_id: input.property_id.clone(),
                position,
            }),
        }
    }
}

/// Recorded from the Go service: see `parity/goldens/retail_view`.
#[test]
fn agencies_see_the_hotels_the_go_service_shows_them() {
    let file = include_bytes!("../../../../../parity/goldens/retail_view/views.jsonl.gz");
    let mut lines = BufReader::new(GzDecoder::new(&file[..])).lines();
    let table: Table = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
    let labels = table.labels();
    let (mut count, mut wrong) = (0, 0);
    for line in lines {
        let line = line.unwrap();
        let case: Case = serde_json::from_str(&line).unwrap_or_else(|error| panic!("{error}: {line}"));
        let view = case.view();
        let found: Vec<answer::Hotel> = case.hotels.iter().map(Found::hotel).collect();
        let mut hotels = view.hotels(&found, &labels, case.now);
        for hotel in &mut hotels {
            // The recording has the property instead of the key.
            let shown = found
                .iter()
                .find(|found| found.property_id == hotel.property_id)
                .unwrap();
            assert_eq!(hotel.content_key, content_key(content_of(shown)));
            hotel.content_key = content_of(shown).to_owned();
        }
        let shown = String::from_utf8(json::to_vec(&hotels).unwrap()).unwrap();
        count += 1;
        if shown != case.expected {
            wrong += 1;
            if wrong <= 3 {
                let at = shown
                    .bytes()
                    .zip(case.expected.bytes())
                    .take_while(|(a, b)| a == b)
                    .count();
                let part = |text: &str| {
                    String::from_utf8_lossy(&text.as_bytes()[at.saturating_sub(300)..text.len().min(at + 150)])
                        .into_owned()
                };
                println!("case {count}\nrust {}\ngo   {}\n", part(&shown), part(&case.expected));
            }
        }
    }
    assert_eq!((count, wrong), (4000, 0));
}
