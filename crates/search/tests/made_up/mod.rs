//! The search service on the clone with made-up suppliers, for every test that compares whole searches
//! with the Go service. The Go recorder has the same ones: see `parity/goldens/search`.

// Every test uses its own part of it.
#![allow(dead_code)]

pub mod book;
pub mod cancel;
pub mod patient;
pub mod quote;

use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use abeds_db::supplier_access;
use abeds_search::access::AccessRules;
use abeds_search::{
    Connections, FxTable, SearchService, Settings, Setup, SupplierPriority, TaxLabel, TaxLabels, TaxText,
};
use abeds_supplier::{
    BedOption, Board, Booking, BookingRequest, CancelPenalty, CancelQuote, CancelResult, CancelRoomsError,
    Confirmation, CreateFailure, Error, ErrorKind, MultiRoomBooker, Offer, Quote, Reference, Refundability,
    RevalidationRequest, RoomCanceller, RoomDetailsChange, RoomDetailsChanger, RoomsCancelQuote, RoomsCancelResult,
    SearchRequest, Snapshot, Supplier, TaxLine, TermsLink,
};
use async_trait::async_trait;
use jiff::{SignedDuration, Timestamp};
use laravel::db;
use laravel::{Application, Result};

pub const DATABASE: &str = "postgres://postgres@127.0.0.1:5435/abeds_catalogue?options=-c%20jit%3Doff";

/// When a test begins that compares nothing recorded. Its dates are written for this day.
const USUAL_DAY: &str = "2026-12-24T12:00:00Z";

/// How long ago the tests of this process live.
static BACK: OnceLock<SignedDuration> = OnceLock::new();

pub fn app() -> Application {
    app_at(USUAL_DAY)
}

/// An application that begins at `moment`, for a test that compares with something recorded then. What is said about
/// a date depends on the day, so on any other one the answers differ.
pub fn app_at(moment: &str) -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", database_at(moment))
        .create()
}

pub fn database() -> String {
    database_at(USUAL_DAY)
}

/// The clone with a clock that begins at `moment`: see `parity/goldens/catalogue/clock.sql`. Then [`clock`] tells the
/// same time.
pub fn database_at(moment: &str) -> String {
    let back = BACK.get_or_init(|| Timestamp::now().duration_since(moment.trim().parse().unwrap()));
    let seconds = back.as_secs();
    format!("{DATABASE}%20-c%20search_path%3Dparity%2Cpg_catalog%2Cpublic%20-c%20parity.back%3D{seconds}s")
}

pub fn clock() -> Timestamp {
    let back = BACK.get().expect("the application comes first");
    Timestamp::now() - SignedDuration::from_secs(back.as_secs())
}

/// Waits for the e-mails to the hotels. A client does not wait for its own, and what becomes of it is stored after the
/// answer.
pub async fn all_requests_sent() -> Result<()> {
    for _ in 0..2000 {
        let waiting = db::query!(
            "SELECT count(*) FROM own_portal.booking_change_requests
             WHERE channel = 'email' AND coalesce(email_status, 'pending') = 'pending'"
        );
        if waiting.scalar::<i64>().await? == Some(0) {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    panic!("an e-mail does not leave");
}

/// The rooms of every property, of which the suppliers sell some.
pub async fn rooms_by_property() -> Result<Arc<HashMap<String, Vec<String>>>> {
    let rooms: Vec<(String, String)> = db::query!(
        r#"SELECT property_id, room_id FROM own_portal.rooms ORDER BY property_id COLLATE "C", room_id COLLATE "C""#
    )
    .select_as()
    .await?;
    let mut rooms_of: HashMap<String, Vec<String>> = HashMap::new();
    for (property_id, room_id) in rooms {
        rooms_of.entry(property_id).or_default().push(room_id);
    }
    Ok(Arc::new(rooms_of))
}

/// The service on the clone, with a made-up supplier behind every profile and account.
pub async fn service() -> Result<Arc<SearchService>> {
    service_keeping(10_000_000, 10_000_000).await
}

/// The same with room for so many offers that can still be quoted, and for so many in kept searches.
pub async fn service_keeping(offer_capacity: usize, kept_offers: usize) -> Result<Arc<SearchService>> {
    let rooms = rooms_by_property().await?;
    let mut connections = Connections::default();
    let supplier = |code, account| {
        let rooms = rooms.clone();
        Arc::new(MadeUp {
            code,
            account,
            is_by_room: false,
            delay: Duration::ZERO,
            rooms,
        })
    };
    let accounts: Vec<(i64, String, bool)> = db::query!(
        "SELECT a.id, s.code, a.enabled FROM own_portal.supplier_accounts a
         JOIN own_portal.suppliers s ON s.id = a.supplier_id"
    )
    .select_as()
    .await?;
    for code in ["expedia", "juniper", "hyperguest", "iol"] {
        connections.insert_main(1, supplier(code, 0));
        for (id, _, is_enabled) in accounts.iter().filter(|(_, of, _)| of == code) {
            connections.insert_account(*id, 1, *is_enabled, supplier(code, *id));
        }
    }

    let mut tax_labels = TaxLabels::default();
    let city_tax = TaxLabel {
        tax_type: "city_tax".into(),
        category: "tax".into(),
        text: TaxText {
            en: "City tax".into(),
            tr: "Şehir vergisi".into(),
        },
    };
    tax_labels.insert("juniper", "Şehir vergisi", city_tax);
    let setup = Setup {
        connections: Arc::new(connections),
        access: Some(Arc::new(AccessRules::new(&supplier_access::load().await?))),
        fx: Arc::new(FxTable::new([
            ("USD", 1.0),
            ("EUR", 0.92),
            ("SAR", 3.75),
            ("AED", 3.6725),
            ("TRY", 41.2),
        ])),
        priority: Arc::new(SupplierPriority::new([("expedia", 30), ("juniper", 20)])),
        tax_labels: Arc::new(tax_labels),
    };
    let settings = Settings {
        candidate_cap: 150,
        candidate_lifetime: SignedDuration::from_mins(2),
        supplier_timeout: Duration::from_secs(8),
        concurrency: NonZeroUsize::new(20).unwrap(),
        stream_window: Duration::ZERO,
        offer_capacity,
        kept_offers,
    };
    Ok(Arc::new(SearchService::new(settings, setup)))
}

/// A supplier whose offers follow from the question alone. The Go recorder has the same one, so
/// every difference in what is asked shows up as other prices.
pub struct MadeUp {
    pub code: &'static str,
    pub account: i64,
    /// Sells room by room, also when one room is asked for. Such an offer prices no whole stay.
    pub is_by_room: bool,
    /// How long a search takes.
    pub delay: Duration,
    pub rooms: Arc<HashMap<String, Vec<String>>>,
}

/// FNV-1a. Its low bits are poor, so the high ones are mixed in.
fn number(text: &str) -> u64 {
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    hash ^ hash >> 29
}

#[async_trait]
impl Supplier for MadeUp {
    fn code(&self) -> &str {
        self.code
    }

    fn max_codes_per_request(&self) -> usize {
        match self.code {
            "expedia" => 60,
            "juniper" => 90,
            "hyperguest" => 25,
            _ => 10,
        }
    }

    fn one_country_per_request(&self) -> bool {
        self.code == "iol"
    }

    fn honours_engine_timeout(&self) -> bool {
        self.code == "juniper"
    }

    /// Only a short one with letters and digits, as some suppliers want it.
    fn lookup_key(&self, idempotency_key: &str) -> String {
        let letters = idempotency_key.chars().filter(char::is_ascii_alphanumeric);
        letters.take(20).collect()
    }

    async fn search(&self, request: &SearchRequest<'_>) -> abeds_supplier::Result<Vec<Offer>> {
        tokio::time::sleep(self.delay).await;
        if number(&format!("{}|{}", self.code, request.property_codes.join(","))).is_multiple_of(13) {
            return Err(Error::new(ErrorKind::Unavailable, "made up failure"));
        }
        let ages = |ages: &[u32]| ages.iter().map(u32::to_string).collect::<Vec<_>>().join(" ");
        let party = request.occupancy.iter();
        let party = party.map(|room| format!("{}[{}]", room.adults, ages(&room.children_ages)));
        let question = format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}",
            self.code,
            self.account,
            request.checkin,
            request.checkout,
            party.collect::<Vec<_>>().join(","),
            request.currency,
            request.nationality,
            request.point_of_sale_country,
            request.single_hotel,
        );
        let nights = (request.checkout - request.checkin).get_days();
        let party = request.occupancy.len().max(1);
        let mut offers = Vec::new();
        for property in request.property_codes {
            let hash = number(&format!("{question}|{property}"));
            if hash.is_multiple_of(5) {
                continue;
            }
            let unknown = vec![format!("unknown-{property}")];
            let rooms = self.rooms.get(property).filter(|_| hash % 23 != 1).unwrap_or(&unknown);
            let slots: Vec<Vec<usize>> = match request.occupancy.len() {
                rooms if self.is_by_room => (0..rooms).map(|at| vec![at]).collect(),
                rooms @ 2.. if ["hyperguest", "iol"].contains(&self.code) => (0..rooms).map(|at| vec![at]).collect(),
                _ => vec![Vec::new()],
            };
            for i in 0..rooms.len().min(1 + (hash >> 8) as usize % 3) {
                let room = &rooms[((hash >> 16) as usize % 1000 + i) % rooms.len()];
                for slot in &slots {
                    let shown = slot.iter().map(usize::to_string).collect::<String>();
                    for n in 0..=(hash >> 24) % 3 {
                        let seed = format!("{question}|{property}|{room}|[{shown}]|{n}");
                        let mut offer = self.offer(&seed, property, room, slot, request.currency);
                        let cents = (offer.total_amount * 100.0).round();
                        let (rate, currency) = (&offer.rate_id, &offer.currency);
                        let state = |bed: usize| {
                            format!("{rate}|{bed}|{cents}|{currency}|{shown}|{nights}|{party}").into_bytes()
                        };
                        let states: Vec<Vec<u8>> = (0..offer.bed_options.len().max(1)).map(state).collect();
                        offer.state.clone_from(&states[0]);
                        for (bed, state) in offer.bed_options.iter_mut().zip(states) {
                            bed.state = state;
                        }
                        offers.push(offer);
                    }
                }
            }
        }
        Ok(offers)
    }

    async fn revalidate(&self, state: &[u8], request: &RevalidationRequest) -> abeds_supplier::Result<Quote> {
        quote::quote(&quote::asked(self.code, self.account, "revalidate", &[state], request))
    }

    fn multi_room(&self) -> Option<&dyn MultiRoomBooker> {
        (self.code == "hyperguest").then_some(self)
    }

    fn quote_windows_cover_rooms(&self) -> bool {
        self.code == "expedia"
    }

    fn terms_links(&self, language: &str) -> Vec<TermsLink> {
        let link = |kind: &str, label: &str, url: &str| TermsLink {
            kind: kind.to_owned(),
            label: label.to_owned(),
            url: url.to_owned(),
        };
        let agent = if language == "tr" {
            "Acente koşulları"
        } else {
            "Agent terms"
        };
        match self.code {
            "expedia" => vec![
                link("supplier_terms", "Terms & conditions", "https://terms.example/?a=1&b=2"),
                link("agent_terms", agent, "https://terms.example/agent"),
            ],
            _ => Vec::new(),
        }
    }

    fn follows_up_unknown_creates(&self) -> bool {
        self.code == "expedia"
    }

    async fn create(&self, state: &[u8], request: &BookingRequest) -> Result<Booking, Box<CreateFailure>> {
        book::create(self.code, self.account, state, request)
    }

    async fn retrieve(&self, reference: &Reference) -> abeds_supplier::Result<Option<Snapshot>> {
        book::retrieve(self.code, self.account, reference)
    }

    async fn cancellation_quote(&self, reference: &Reference) -> abeds_supplier::Result<CancelQuote> {
        self.about(reference).quote()
    }

    async fn cancel(&self, reference: &Reference, reason: &str) -> abeds_supplier::Result<CancelResult> {
        self.about(reference).cancel(reason)
    }

    fn room_canceller(&self) -> Option<&dyn RoomCanceller> {
        ["expedia", "iol"].contains(&self.code).then_some(self)
    }

    fn room_details(&self) -> Option<&dyn RoomDetailsChanger> {
        (self.code == "expedia").then_some(self)
    }
}

#[async_trait]
impl RoomDetailsChanger for MadeUp {
    async fn change_room_details(
        &self,
        reference: &Reference,
        change: &RoomDetailsChange,
    ) -> abeds_supplier::Result<()> {
        self.about(reference).change_room_details(change)
    }
}

#[async_trait]
impl RoomCanceller for MadeUp {
    async fn cancellation_quote_rooms(
        &self,
        reference: &Reference,
        rooms: &[usize],
    ) -> abeds_supplier::Result<RoomsCancelQuote> {
        self.about(reference).quote_rooms(rooms)
    }

    async fn cancel_rooms(
        &self,
        reference: &Reference,
        rooms: &[usize],
        reason: &str,
    ) -> Result<RoomsCancelResult, CancelRoomsError> {
        self.about(reference).cancel_rooms(rooms, reason)
    }
}

#[async_trait]
impl MultiRoomBooker for MadeUp {
    async fn revalidate_selection(
        &self,
        states: &[&[u8]],
        request: &RevalidationRequest,
    ) -> abeds_supplier::Result<Quote> {
        let what = "revalidate_selection";
        quote::quote(&quote::asked(self.code, self.account, what, states, request))
    }
}

impl MadeUp {
    fn about<'a>(&'a self, reference: &'a Reference) -> cancel::Asked<'a> {
        cancel::Asked {
            supplier: self.code,
            account: self.account,
            reference,
        }
    }

    fn offer(&self, seed: &str, property: &str, room: &str, slot: &[usize], asked: &str) -> Offer {
        let hash = number(seed);
        let bits = |at: u32, count: u64| (hash >> at) % count;
        let id = format!("r{hash:x}");
        let total_amount = if bits(5, 9) == 0 {
            120.0
        } else {
            (4000 + bits(3, 60_000)) as f64 / 100.0
        };
        let currency = match self.code {
            _ if bits(13, 211) == 0 => "XXX",
            "expedia" => asked,
            "juniper" => "EUR",
            "hyperguest" => "SAR",
            _ => "AED",
        };
        let penalty = |start: &str| CancelPenalty {
            start: start.to_owned(),
            ..Default::default()
        };
        let half = CancelPenalty {
            end: "2027-05-25T10:00:00+03:00".to_owned(),
            percent: 50.0,
            ..penalty("2027-05-20T10:00:00Z")
        };
        let all = CancelPenalty {
            amount: total_amount,
            currency: currency.to_owned(),
            ..penalty("2027-05-25T10:00:00+03:00")
        };
        let tax = |kind: &str, name: &str, amount, included| TaxLine {
            kind: kind.to_owned(),
            name: name.to_owned(),
            amount,
            currency: currency.to_owned(),
            included,
            ..Default::default()
        };
        let bed = |id: &str, description: &str| BedOption {
            id: id.to_owned(),
            description: description.to_owned(),
            beds: Vec::new(),
            state: Vec::new(),
        };
        let when = |condition: bool, values: Vec<_>| if condition { values } else { Vec::new() };
        Offer {
            supplier_code: self.code.to_owned(),
            property_id: property.to_owned(),
            room_id: room.to_owned(),
            room_name: format!("Their name of {room}"),
            board: (bits(11, 6) as usize).checked_sub(1).map(|board| Board::ALL[board]),
            board_name: "Kahvaltı & more".to_owned(),
            refundable: bits(7, 2) == 0,
            refundability: match bits(9, 4) {
                0 => None,
                1 => Some(Refundability::Refundable),
                2 => Some(Refundability::NonRefundable),
                _ => Some(Refundability::PartiallyRefundable),
            },
            cancel_penalties: when(bits(17, 3) > 0, vec![half, all]),
            total_amount,
            currency: currency.to_owned(),
            confirmation: Some(if self.code == "iol" && bits(15, 2) == 0 {
                Confirmation::OnRequest
            } else {
                Confirmation::Instant
            }),
            expires_at: None,
            tax_lines: if bits(19, 4) == 0 {
                vec![
                    tax("tax", "Şehir vergisi", 12.5, false),
                    tax("fee", "Resort", 7.0, true),
                ]
            } else {
                Vec::new()
            },
            remarks: if bits(21, 5) == 0 {
                vec!["Bring <a passport>".to_owned()]
            } else {
                Vec::new()
            },
            room_indexes: slot.to_vec(),
            bed_options: if self.code == "expedia" && bits(23, 3) == 0 {
                vec![bed("king", "1 King Bed"), bed("twin", "2 Twin Beds")]
            } else {
                Vec::new()
            },
            nonrefundable_ranges: Vec::new(),
            rate_id: id,
            state: Vec::new(),
        }
    }
}
