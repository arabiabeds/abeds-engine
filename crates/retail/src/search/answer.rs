//! What a search shows an agent: hotels, rooms and rates in the agency's own prices and terms.
//!
//! An answer is made from what the search found each time somebody reads it, and never kept. It depends on nothing but
//! the state of the search it is made from, so whoever reads the same state gets the same answer.
//!
//! No supplier is named anywhere. Two things would tell which one it is and are therefore hidden behind numbers of our
//! own: the rates that can be booked together (`group`) and the property the content comes from (`content_key`).

use std::cmp::Ordering;
use std::sync::LazyLock;

use abeds_booking::{Sold, schedule};
use abeds_db::booking_room::BookingRoom;
use abeds_foundation::json::{parse_rfc3339, rfc3339};
use abeds_search::answer::{self, RatePlan};
use abeds_search::offer::{Board, Confirmation, Refundability};
use abeds_search::{TaxLabels, lower_case, metres};
use jiff::civil::Date;
use jiff::{SignedDuration, Timestamp};
use serde::Serialize;
use sha2::{Digest as _, Sha256};

use super::input::{Occupancy, Order, Wishes};
use crate::pricing::{Chain, Price};
use crate::taxes::{Priced, Taxes, taxes};
use crate::terms::{AgencyTerms, CancelStep, Label, earlier};

/// One bookable hotel.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Hotel<'a> {
    pub property_id: &'a str,
    pub name: &'a str,
    pub address: &'a str,
    pub city: &'a str,
    pub country_code: &'a str,
    pub star_rating: f64,
    pub image_url: &'a str,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    /// Another one when the content comes from another property, because another supplier is cheapest now. The hotel's
    /// page has the key of what it shows, so a page can tell whether that is still the hotel in the list.
    pub content_key: String,
    /// From the hotel that was searched for, as the crow flies.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance_m: Option<i64>,
    /// This is the hotel that was searched for.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub reference: bool,
    /// The cheapest way to book the whole party.
    pub min_nightly: f64,
    pub min_total: f64,
    pub boards: Vec<Board>,
    pub refundability: Vec<Refundability>,
    pub rooms: Vec<Room<'a>>,
}

/// One room type with its rates, the cheapest first.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Room<'a> {
    pub room_id: &'a str,
    /// Empty when all we have is the supplier's number for it.
    pub name: &'a str,
    pub rates: Vec<Rate<'a>>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Rate<'a> {
    pub offer_id: &'a str,
    pub board_type: Board,
    pub board_name: &'a str,
    /// In the agency's terms, as is the deadline.
    pub refundability: Refundability,
    /// Until when the agency cancels for free; empty when it cannot.
    pub cancel_deadline: String,
    /// Whether an empty deadline means that there is none. Some suppliers tell their terms only for a quote.
    pub deadline_known: bool,
    pub confirmation: Confirmation,
    /// The requested rooms the price is for, counted from 0. Left out when it is for all of them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub room_indexes: Vec<u8>,
    /// Rates with the same number can be booked together: one booking is at one supplier.
    #[serde(serialize_with = "as_text")]
    pub group: usize,
    #[serde(flatten)]
    pub price: Price,
    /// Only on a hotel's own page, like the schedule.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub taxes: Option<Taxes<'a>>,
    #[serde(skip_serializing_if = "str::is_empty")]
    pub bed_type: &'a str,
    /// The first one is the rate's own. The others are asked for by their ids, at the same price.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bed_options: Vec<BedOption<'a>>,
    /// Left out when nobody knows; empty when a cancellation never costs anything.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cancel_schedule: Option<Vec<CancelStep>>,
}

impl Rate<'_> {
    /// Whether an agent means this rate by an id. Each of its beds has one of its own.
    pub(crate) fn is_named(&self, id: &str) -> bool {
        self.offer_id == id || self.bed_options.iter().any(|bed| bed.offer_id == id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct BedOption<'a> {
    pub offer_id: &'a str,
    pub description: &'a str,
}

fn as_text<S: serde::Serializer>(number: &usize, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_str(number)
}

/// Everything the agency's view of a search depends on, besides what was found.
pub(crate) struct View {
    pub chain: Chain,
    pub cancel_buffer: SignedDuration,
    pub wishes: Wishes,
    pub checkin: Date,
    pub checkout: Date,
    pub nights: u32,
    pub currency: String,
    /// The requested rooms.
    pub party: Vec<Occupancy>,
    /// The search is for one hotel's page.
    pub is_for_one_hotel: bool,
    pub reference: Option<Reference>,
}

/// The hotel the distances are measured from.
pub(crate) struct Reference {
    pub hotel_id: String,
    pub position: (f64, f64),
}

/// A rate with the plan it was made from.
pub(crate) struct Sale<'a, 'p> {
    pub room: &'p answer::Room<'a>,
    pub plan: &'p RatePlan<'a>,
    pub rate: Rate<'a>,
}

impl<'a> Sale<'a, '_> {
    /// The room's name, unless it is only the supplier's number for the room.
    pub fn room_name(&self) -> &'a str {
        room_name(self.room)
    }
}

impl View {
    /// The hotels an agent sees, in the order they asked for. `now` is the moment the search was in this state.
    pub fn hotels<'a>(&'a self, found: &[answer::Hotel<'a>], labels: &'a TaxLabels, now: Timestamp) -> Vec<Hotel<'a>> {
        let mut hotels: Vec<Hotel> = found
            .iter()
            .filter_map(|hotel| self.hotel(hotel, labels, now))
            .collect();
        hotels.sort_by(|a, b| self.wishes.order.compare(a, b));
        hotels
    }

    /// `None` when nothing in the hotel can be booked for the whole party.
    pub fn hotel<'a>(&'a self, found: &answer::Hotel<'a>, labels: &'a TaxLabels, now: Timestamp) -> Option<Hotel<'a>> {
        let mut rooms: Vec<Room> = Vec::with_capacity(found.rooms.len());
        let (mut boards, mut refundability) = (Vec::new(), Vec::new());
        let mut last: Option<&answer::Room> = None;
        for sale in self.sales(found, labels, now) {
            if !boards.contains(&sale.rate.board_type) {
                boards.push(sale.rate.board_type);
            }
            if !refundability.contains(&sale.rate.refundability) {
                refundability.push(sale.rate.refundability);
            }
            // By the room itself: two suppliers can have the same id for different rooms.
            if last.is_none_or(|last| !std::ptr::eq(last, sale.room)) {
                rooms.push(Room {
                    room_id: sale.room.room_id,
                    name: room_name(sale.room),
                    rates: Vec::with_capacity(sale.room.rates.len()),
                });
                last = Some(sale.room);
            }
            rooms.last_mut()?.rates.push(sale.rate);
        }
        let (min_nightly, min_total) = cheapest(&rooms, self.party.len())?;
        for room in &mut rooms {
            room.rates.sort_by(|a, b| a.price.total.total_cmp(&b.price.total));
        }
        rooms.sort_by(|a, b| a.rates[0].price.total.total_cmp(&b.rates[0].price.total));
        boards.sort_by_key(|board| Board::ALL.iter().position(|other| other == board));
        let position = found.latitude.zip(found.longitude);
        let reference = self.reference.as_ref().zip(position);
        Some(Hotel {
            property_id: found.property_id,
            name: found.name,
            address: found.address,
            city: found.city,
            country_code: found.country_code,
            star_rating: found.star_rating,
            image_url: found.image_url,
            latitude: found.latitude,
            longitude: found.longitude,
            content_key: content_key(content_of(found)),
            distance_m: reference.map(|(reference, position)| metres(reference.position, position)),
            reference: reference.is_some_and(|(reference, _)| reference.hotel_id == found.property_id),
            min_nightly,
            min_total,
            boards,
            refundability,
            rooms,
        })
    }

    /// Whether the hotel is among the results at all.
    pub fn is_bookable(&self, found: &answer::Hotel, now: Timestamp) -> bool {
        self.hotel(found, &TaxLabels::default(), now).is_some()
    }

    /// Every rate of the hotel the agency can have, room by room. A supplier's rates get the number of the group in
    /// the order in which the first of them comes.
    pub fn sales<'a, 'p>(
        &'a self,
        found: &'p answer::Hotel<'a>,
        labels: &'a TaxLabels,
        now: Timestamp,
    ) -> Vec<Sale<'a, 'p>> {
        let mut groups = Vec::new();
        let mut sales = Vec::new();
        for room in &found.rooms {
            for plan in &room.rates {
                if !covers(&plan.room_indexes, self.party.len()) {
                    continue;
                }
                let Some(mut rate) = self.rate(plan, labels, now) else {
                    continue;
                };
                let seller = (plan.member_supplier, plan.property_id);
                let place = groups.iter().position(|group| *group == seller).unwrap_or_else(|| {
                    groups.push(seller);
                    groups.len() - 1
                });
                rate.group = place + 1;
                sales.push(Sale { room, plan, rate });
            }
        }
        sales
    }

    /// `None` for a rate the agency cannot have: one without a price in its currency, or one it did not ask for.
    fn rate<'a>(&'a self, plan: &RatePlan<'a>, labels: &'a TaxLabels, now: Timestamp) -> Option<Rate<'a>> {
        let is_priced = plan.total_rate > 0.0 && plan.currency.eq_ignore_ascii_case(&self.currency);
        if plan.offer_id.is_empty() || !is_priced {
            return None;
        }
        let price = self
            .chain
            .price(plan.total_rate, self.nights, self.wishes.markup_percent);
        let steps = self.steps(plan, now);
        let terms = AgencyTerms {
            steps: &steps,
            buffer: self.cancel_buffer,
        };
        let deadline = parse_rfc3339(&plan.cancel_deadline);
        let label = if steps.is_empty() {
            self.label_without_terms(plan, deadline, now)
        } else {
            terms.label(plan.refundability, deadline, now)
        };
        let board = plan.board_type.unwrap_or(Board::RoomOnly);
        let Wishes {
            boards, refundability, ..
        } = &self.wishes;
        let is_wanted = (boards.is_empty() || boards.contains(&board))
            && (refundability.is_empty() || refundability.contains(&label.refundability));
        if !is_wanted {
            return None;
        }
        let beds = plan.bed_options.iter().map(|bed| BedOption {
            offer_id: bed.rate_id,
            description: bed.description,
        });
        Some(Rate {
            offer_id: plan.offer_id,
            board_type: board,
            board_name: plan.board_name,
            refundability: label.refundability,
            cancel_deadline: label.deadline.map(rfc3339).unwrap_or_default(),
            deadline_known: label.is_deadline_known,
            confirmation: plan.confirmation.unwrap_or(Confirmation::Instant),
            room_indexes: plan.room_indexes.clone(),
            group: 0,
            price,
            taxes: self.is_for_one_hotel.then(|| self.taxes(plan, price, labels)).flatten(),
            bed_type: if plan.bed_options.is_empty() { "" } else { plan.bed_type },
            bed_options: beds.collect(),
            cancel_schedule: (self.is_for_one_hotel && !steps.is_empty())
                .then(|| terms.schedule(label.refundability, price.net_total, price.total, now)),
        })
    }

    pub fn taxes<'a>(&'a self, plan: &RatePlan<'a>, price: Price, labels: &'a TaxLabels) -> Option<Taxes<'a>> {
        let priced = Priced {
            supplier_code: plan.member_supplier,
            labels,
            currency: &self.currency,
            sale: price.total,
            net: price.net_total,
        };
        taxes(&plan.tax_lines, priced)
    }

    /// Our own refund from now on, in the supplier's currency. Empty when it is not known: the supplier told no terms
    /// yet, or a window has its price in another currency than the rate. A guess would promise a refund.
    fn steps(&self, plan: &RatePlan, now: Timestamp) -> Vec<abeds_booking::Step> {
        let has_terms = !plan.cancel_penalties.is_empty()
            || !plan.cancel_deadline.is_empty()
            || plan.refundability == Refundability::NonRefundable;
        let is_foreign = plan.cancel_penalties.iter().any(|window| {
            window.amount > 0.0
                && !window.currency.is_empty()
                && !window.currency.eq_ignore_ascii_case(plan.supplier_currency)
        });
        if !has_terms || is_foreign || plan.supplier_total_rate <= 0.0 {
            return Vec::new();
        }
        let room = BookingRoom {
            room_index: 1,
            total_amount: plan.supplier_total_rate,
            refundable: plan.refundable,
            refundability: plan.refundability.as_str().to_owned(),
            cancel_deadline: plan.cancel_deadline.clone().into_owned(),
            cancel_penalties: plan.cancel_penalties.iter().map(Into::into).collect(),
            ..Default::default()
        };
        let sold = Sold {
            rooms: &[room],
            total: plan.supplier_total_rate,
            currency: plan.supplier_currency,
            checkin: self.checkin,
            checkout: self.checkout,
            refundable: plan.refundable,
        };
        schedule(sold, now, &|_, _, _| None)
    }

    /// The label of a rate whose steps are not known: the supplier's own, with a deadline that ends one buffer
    /// earlier.
    fn label_without_terms(&self, plan: &RatePlan, deadline: Option<Timestamp>, now: Timestamp) -> Label {
        let label = Label {
            refundability: plan.refundability,
            deadline: None,
            is_deadline_known: false,
        };
        // Expedia says "not refundable" of a rate of which some nights never are. Its first window starts at once.
        let is_charged_already = plan.refundability == Refundability::PartiallyRefundable
            && !plan.refundable
            && deadline.is_some_and(|deadline| deadline <= now);
        if plan.refundability == Refundability::NonRefundable || is_charged_already {
            return Label {
                is_deadline_known: true,
                ..label
            };
        }
        match deadline.map(|deadline| earlier(deadline, self.cancel_buffer)) {
            None => label,
            Some(own) if own > now => Label {
                deadline: Some(own),
                is_deadline_known: true,
                ..label
            },
            Some(_) => Label {
                refundability: Refundability::NonRefundable,
                deadline: None,
                is_deadline_known: true,
            },
        }
    }
}

impl Order {
    fn compare(self, a: &Hotel, b: &Hotel) -> Ordering {
        let by_price = || a.min_nightly.total_cmp(&b.min_nightly);
        match self {
            Self::Price => by_price(),
            Self::PriceDesc => by_price().reverse(),
            Self::Stars => b.star_rating.total_cmp(&a.star_rating).then_with(by_price),
            Self::Name => lower_case(a.name).cmp(&lower_case(b.name)),
            Self::Distance => {
                let distance = |hotel: &Hotel| (!hotel.reference, hotel.distance_m.unwrap_or(i64::MAX));
                distance(a).cmp(&distance(b)).then_with(by_price)
            }
        }
    }
}

/// The price per night and in total of the cheapest way to book `party` rooms: one rate for all of them, or the
/// cheapest rate for each from one supplier. `None` when there is no way.
fn cheapest(rooms: &[Room], party: usize) -> Option<(f64, f64)> {
    let rates = || rooms.iter().flat_map(|room| &room.rates);
    let mut best: Option<(f64, f64)> = None;
    let mut consider = |nightly: f64, total: f64| {
        if best.is_none_or(|(best, _)| nightly < best) {
            best = Some((nightly, total));
        }
    };
    for rate in rates().filter(|rate| rate.room_indexes.is_empty()) {
        consider(rate.price.nightly, rate.price.total);
    }
    let groups = rates().map(|rate| rate.group).max().unwrap_or(0);
    for group in 1..=groups {
        let mut slots: Vec<Option<Price>> = vec![None; party];
        for rate in rates().filter(|rate| rate.group == group) {
            if let [index] = rate.room_indexes[..]
                && let Some(slot) = slots.get_mut(usize::from(index))
                && slot.is_none_or(|cheapest| rate.price.nightly < cheapest.nightly)
            {
                *slot = Some(rate.price);
            }
        }
        if let Some(prices) = slots.into_iter().collect::<Option<Vec<Price>>>() {
            consider(
                prices.iter().map(|price| price.nightly).sum(),
                prices.iter().map(|price| price.total).sum(),
            );
        }
    }
    best
}

/// Whether a rate is for all requested rooms or for exactly one of them. One for some of them cannot be combined into
/// a booking.
fn covers(room_indexes: &[u8], party: usize) -> bool {
    match room_indexes {
        [] => true,
        [index] => usize::from(*index) < party,
        _ => false,
    }
}

fn room_name<'a>(room: &answer::Room<'a>) -> &'a str {
    let name = room.name.trim();
    if name == room.room_id || name.bytes().all(|byte| byte.is_ascii_digit()) {
        return "";
    }
    name
}

/// The property the hotel's content is read from: the one whose rate is cheapest. Without any content it is the hotel
/// itself, and reading that finds whatever there is.
pub(super) fn content_of<'a>(found: &answer::Hotel<'a>) -> &'a str {
    if found.content_property_id.is_empty() {
        found.property_id
    } else {
        found.content_property_id
    }
}

/// The same number for the same property, and no way back: the ids are known, so a plain hash could be tried out. The
/// salt changes with every start, which no search outlives.
pub(super) fn content_key(property_id: &str) -> String {
    static SALT: LazyLock<[u8; 16]> = LazyLock::new(rand::random);

    let hash = Sha256::new().chain_update(*SALT).chain_update(property_id).finalize();
    hex::encode(&hash[..8])
}

#[cfg(test)]
mod tests;
