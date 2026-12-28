//! The rates of test mode, where no supplier is asked.
//!
//! A test credential searches, quotes and books against made-up prices. They are a pure function of
//! the property, the room and the stay, so the same search always gives the same numbers and a quote
//! can check a price without anything being stored:
//!
//! ```text
//! seed    FNV-1a over the property id, and the room id where the value belongs to a room
//! nightly = base price of the property × star × month of check-in × room
//! rates   = a flexible one, sometimes one with a board, sometimes a cheaper non-refundable one
//! ```
//!
//! The numbers and the ids are the contract of test mode: partners have written their tests against
//! them. Live traffic is never priced here.

use abeds_supplier::{Board, Confirmation};
use jiff::ToSpan as _;
use jiff::civil::Date;

use crate::money::{round1, round2};

/// Every rate id of test mode starts like this.
pub const ID_PREFIX: &str = "rate_";

/// A price is in this currency when the caller names none.
pub const DEFAULT_CURRENCY: &str = "USD";

/// By month of check-in, from January.
const SEASON: [f64; 12] = [0.88, 0.90, 0.96, 1.02, 1.06, 1.14, 1.22, 1.24, 1.08, 1.00, 0.92, 1.10];

/// What a test rate is priced from.
#[derive(Clone, Copy, Debug)]
pub struct Stay<'a> {
    pub property_id: &'a str,
    pub room_id: &'a str,
    /// The property's own star. 0 means unknown, which prices it with a star made up from its id.
    pub star: f64,
    pub checkin: Date,
    pub nights: u32,
}

/// One rate of test mode. Its amounts are in whatever currency the search asked for: the numbers are
/// the same in all of them.
#[derive(Clone, Debug, PartialEq)]
pub struct TestRate {
    kind: Kind,
    pub nightly: f64,
    /// Without `taxes`.
    pub total: f64,
    pub taxes: f64,
    pub total_with_taxes: f64,
    pub board: Board,
    pub includes_wifi: bool,
    pub payment_type: &'static str,
    /// In RFC 3339; empty for a rate that is never refunded.
    pub cancel_deadline: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Flexible,
    /// Breakfast or half board.
    Board,
    Saver,
}

impl TestRate {
    pub fn id(&self, stay: &Stay) -> String {
        let suffix = match self.kind {
            Kind::Flexible => "flex",
            Kind::Board => "board",
            Kind::Saver => "nonref",
        };
        if stay.room_id.is_empty() {
            format!("{ID_PREFIX}{}_{suffix}", stay.property_id)
        } else {
            format!("{ID_PREFIX}{}_{}_{suffix}", stay.property_id, stay.room_id)
        }
    }

    pub fn name(&self) -> &'static str {
        match (self.kind, self.board) {
            (Kind::Flexible, _) => "Flexible Rate - Free Cancellation",
            (Kind::Board, Board::HalfBoard) => "Half Board - Fully Refundable",
            (Kind::Board, _) => "Bed & Breakfast - Fully Refundable",
            (Kind::Saver, _) => "Advance Saver - Non-Refundable",
        }
    }

    pub fn is_refundable(&self) -> bool {
        self.kind != Kind::Saver
    }

    pub fn cancellation_policy(&self) -> String {
        if self.is_refundable() {
            format!(
                "Free cancellation until {}. 100% refund, no charge.",
                self.cancel_deadline
            )
        } else {
            "Non-refundable. No refund is available for cancellation or no-show.".to_owned()
        }
    }
}

/// The one to three rates of a room.
pub fn rates(stay: &Stay) -> Vec<TestRate> {
    let nightly = nightly(stay);
    let seed = seed(&["plans", stay.property_id, stay.room_id]);
    let pays_now = (seed >> 5).is_multiple_of(2);
    let includes_wifi = !(seed >> 17).is_multiple_of(10);
    let rate = |kind, nightly: f64, board, pays_now| {
        let nights = f64::from(stay.nights.max(1));
        let total = round2(nightly * nights);
        let taxes = round2(total * 0.115 + 3.75 * nights);
        TestRate {
            kind,
            nightly,
            total,
            taxes,
            total_with_taxes: round2(total + taxes),
            board,
            includes_wifi,
            payment_type: if pays_now { "pay_now" } else { "pay_at_property" },
            cancel_deadline: if kind == Kind::Saver {
                String::new()
            } else {
                format!("{}T18:00:00Z", stay.checkin.saturating_sub(2.days()))
            },
        }
    };

    let board = if seed.is_multiple_of(3) {
        Board::Breakfast
    } else {
        Board::RoomOnly
    };
    let mut rates = vec![rate(Kind::Flexible, nightly, board, pays_now)];
    if (seed >> 11) % 2 == 1 {
        let (board, factor) = if (seed >> 13).is_multiple_of(3) {
            (Board::HalfBoard, 1.34)
        } else {
            (Board::Breakfast, 1.16)
        };
        rates.push(rate(Kind::Board, round2(nightly * factor), board, pays_now));
    }
    if (seed >> 23) % 2 == 1 {
        rates.push(rate(Kind::Saver, round2(nightly * 0.85), Board::RoomOnly, true));
    }
    rates
}

/// The rate with this id, or `None` for an id that test mode never gave out for this stay.
pub fn find(stay: &Stay, rate_id: &str) -> Option<TestRate> {
    // Every live rate is asked about, and none of them needs its prices made up.
    if !rate_id.starts_with(ID_PREFIX) {
        return None;
    }
    rates(stay).into_iter().find(|rate| rate.id(stay) == rate_id)
}

/// The price of a night of the flexible rate.
pub fn nightly(stay: &Stay) -> f64 {
    let base = 55.0 + (seed(&[stay.property_id]) % 34501) as f64 / 100.0;
    let star = 0.72 + 0.12 * (star(stay).clamp(1.0, 5.0) - 1.0);
    let season = SEASON[stay.checkin.month() as usize - 1];
    let room = if stay.room_id.is_empty() {
        1.0
    } else {
        0.85 + (seed(&[stay.property_id, stay.room_id]) % 71) as f64 / 100.0
    };
    round2((base * star * season * room).max(25.0))
}

/// The star the property is priced with. An answer never shows a made-up one.
fn star(stay: &Stay) -> f64 {
    if stay.star > 0.0 {
        return round1(stay.star);
    }
    // Weighted towards the middle, as real stars are.
    match seed(&["star", stay.property_id]) % 100 {
        0..4 => 1.0,
        4..8 => 1.5,
        8..24 => 2.0,
        24..36 => 2.5,
        36..62 => 3.0,
        62..76 => 3.5,
        76..88 => 4.0,
        88..96 => 4.5,
        _ => 5.0,
    }
}

/// The room a property without any room content is sold with in test mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TestRoom {
    pub name: &'static str,
    pub bed_summary: &'static str,
    pub category: &'static str,
    pub max_occupancy: u32,
}

impl TestRoom {
    pub fn id(property_id: &str) -> String {
        format!("syn_{property_id}_1")
    }

    pub fn of(property_id: &str) -> Self {
        let seed = seed(&["synthroom", property_id]);
        let (name, bed_summary, category) = match seed % 4 {
            0 => ("Standard Double Room", "1 Double Bed", "Standard"),
            1 => ("Deluxe King Room", "1 King Bed", "Deluxe"),
            2 => ("Superior Twin Room", "2 Twin Beds", "Superior"),
            _ => ("Classic Queen Room", "1 Queen Bed", "Classic"),
        };
        Self {
            name,
            bed_summary,
            category,
            max_occupancy: 2 + ((seed >> 9) % 3) as u32,
        }
    }

    /// The test room behind a room id, or `None` for every other room.
    pub(crate) fn find(property_id: &str, room_id: &str) -> Option<Self> {
        let is_test_room = room_id
            .strip_prefix("syn_")
            .and_then(|rest| rest.strip_suffix("_1"))
            .is_some_and(|property| property == property_id);
        is_test_room.then(|| Self::of(property_id))
    }
}

/// How a quote of the room is confirmed. Expedia confirms at once, as in live traffic; of the rooms of
/// every other supplier about one in five waits for the hotel, so that a partner meets that case too.
pub fn confirmation(supplier_code: &str, property_id: &str, room_id: &str) -> Confirmation {
    let is_expedia = ["", "expedia"].contains(&supplier_code);
    if !is_expedia && seed(&["confirmation", supplier_code, property_id, room_id]).is_multiple_of(5) {
        return Confirmation::OnRequest;
    }
    Confirmation::Instant
}

/// FNV-1a of 64 bits over the parts with a zero byte between them: the only source of chance here.
pub fn seed(parts: &[&str]) -> u64 {
    let bytes = parts.iter().enumerate().flat_map(|(at, part)| {
        let separator = (at > 0).then_some(0);
        separator.into_iter().chain(part.bytes())
    });
    bytes.fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}
