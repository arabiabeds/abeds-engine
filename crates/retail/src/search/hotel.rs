//! The page of one hotel: what it is like, what its rooms look like, and what is not free.
//!
//! A page opened from a search shows the property whose rate is the cheapest there, which is the hotel of the list. It
//! is never put together from two suppliers: a wrong mapping may find a wrong price, but it must not show a wrong
//! room. Whatever the page is told, it names the hotel by the id it was asked for, so an agent never learns a
//! supplier's id.

use std::collections::{BTreeMap, BTreeSet};

use abeds_auth::retail::{Permission, RetailPrincipal};
use abeds_content::{CheckinTerms, CheckoutTerms, Property};
use abeds_db::{Result, regions, rooms};
use abeds_foundation::json::{Any, to_raw};
use serde::Serialize;
use serde_json::value::RawValue;

use super::answer::{content_key, content_of};
use super::run::Run;
use crate::{RetailService, refused, require};

const MAX_IMAGES: usize = 30;
const MAX_NEARBY: u64 = 10;
/// How many photos each room on offer has.
const ROOM_PHOTOS: u64 = 3;
const MAX_UNAVAILABLE: usize = 30;

/// `GET /hotels/{id}`.
#[derive(Debug, Serialize)]
pub struct HotelPage {
    pub property_id: String,
    /// See [`Hotel::content_key`](super::Hotel::content_key).
    pub content_key: String,
    pub name: String,
    pub address: String,
    pub city: String,
    pub country_code: String,
    pub star_rating: f64,
    pub phone: String,
    pub checkin_begin: String,
    pub checkin_end: String,
    pub checkout_time: String,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub images: Vec<String>,
    pub amenities: Vec<String>,
    pub checkin_instructions: String,
    pub nearby: Vec<NearbyPlace>,
    pub hotel_policies: HotelPolicies,
}

/// A sight, a neighbourhood or an airport.
#[derive(Debug, Serialize)]
pub struct NearbyPlace {
    pub name: String,
    pub r#type: String,
    pub latitude: f64,
    pub longitude: f64,
    pub distance_m: i64,
}

/// What the hotel itself asks of its guests. The fees and policies are texts under the supplier's own keys.
#[derive(Debug, Serialize)]
pub struct HotelPolicies {
    pub checkin: CheckinTerms,
    pub checkout: CheckoutTerms,
    pub fees: BTreeMap<String, Vec<String>>,
    pub policies: BTreeMap<String, Vec<String>>,
}

/// `GET /hotels/{id}/rooms`: what a page opened from a search needs beside the rates it has.
#[derive(Debug, Default, Serialize)]
pub struct HotelRooms {
    /// Every supplier has answered, so a room without a rate is really taken.
    pub done: bool,
    pub rooms: Vec<RoomPhotos>,
    /// The rooms of the hotel that nobody offers for these dates.
    pub unavailable: Vec<UnavailableRoom>,
    /// The taxes of each rate, by the rate's offer id: a list of hotels does not show them.
    pub taxes: BTreeMap<String, Box<RawValue>>,
}

#[derive(Debug, Serialize)]
pub struct RoomPhotos {
    pub room_id: String,
    pub images: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct UnavailableRoom {
    pub room_id: String,
    pub name: String,
    pub images: Vec<String>,
}

impl RetailService {
    /// `search_id` names the search the page was opened from. One that is over or somebody else's counts as none, and
    /// then the page shows the property the hotel presents everywhere else.
    pub async fn hotel(&self, who: &RetailPrincipal, property_id: &str, search_id: &str) -> Result<HotelPage> {
        require(who, Permission::Search)?;
        let property_id = property_id.trim();
        let run = self.searches.of_user(search_id, who.user.id, (self.clock)());
        let shown = run.and_then(|run| content_in(&run, property_id));
        let shown = shown.as_deref().unwrap_or(property_id);
        let found = abeds_content::property(shown, &self.search.amenities(), None).await;
        let found = found.map_err(refused)?;
        let hotel_policies = HotelPolicies::of(&found);
        let summary = found.summary;

        let nearby = match summary.latitude.zip(summary.longitude) {
            Some((latitude, longitude)) => nearby(latitude, longitude, &summary.country_code).await,
            None => Vec::new(),
        };
        let urls = found.images.into_iter().map(|image| image.url);
        let amenities = found.amenities.into_iter().map(|amenity| amenity.name);
        Ok(HotelPage {
            property_id: property_id.to_owned(),
            content_key: content_key(shown),
            name: summary.name,
            address: summary.address,
            city: summary.city,
            country_code: summary.country_code,
            star_rating: summary.star_rating,
            phone: summary.phone,
            checkin_begin: summary.checkin_begin,
            checkin_end: summary.checkin_end,
            checkout_time: summary.checkout_time,
            latitude: summary.latitude,
            longitude: summary.longitude,
            images: urls.take(MAX_IMAGES).collect(),
            amenities: amenities.filter(|name| !name.is_empty()).collect(),
            checkin_instructions: found.checkin_instructions,
            nearby,
            hotel_policies,
        })
    }

    /// The photos and taxes of what the search offers in a hotel. Nothing for a search that is over or somebody
    /// else's.
    pub async fn hotel_rooms(&self, who: &RetailPrincipal, property_id: &str, search_id: &str) -> Result<HotelRooms> {
        require(who, Permission::Search)?;
        let property_id = property_id.trim();
        let Some(run) = self.searches.of_user(search_id, who.user.id, (self.clock)()) else {
            return Ok(HotelRooms::default());
        };
        let done = run.newest().is_some_and(|state| state.is_complete);

        let labels = self.search.setup().tax_labels.clone();
        // The rooms on offer under the property each of them belongs to, and their names.
        let mut offered: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut names = BTreeSet::new();
        let mut taxes = BTreeMap::new();
        for state in run.states() {
            let Some(hotel) = state.outcome().and_then(|outcome| outcome.hotel(property_id)) else {
                continue;
            };
            for sale in run.view.sales(&hotel, &labels, state.at) {
                names.insert(plain(sale.room_name()));
                if !sale.plan.property_id.is_empty() && !sale.room.room_id.is_empty() {
                    let rooms = offered.entry(sale.plan.property_id.to_owned()).or_default();
                    rooms.insert(sale.room.room_id.to_owned());
                }
                if let Some(block) = run.view.taxes(sale.plan, sale.rate.price, &labels) {
                    let block = to_raw(&block)?;
                    let beds = sale.rate.bed_options.iter().map(|bed| bed.offer_id);
                    for offer_id in beds.chain([sale.rate.offer_id]) {
                        taxes.insert(offer_id.to_owned(), block.clone());
                    }
                }
            }
        }

        let mut photos: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (property_id, room_ids) in &offered {
            for (room_id, images) in photos_of(property_id, room_ids).await {
                photos.entry(room_id).or_insert(images);
            }
        }
        let is_offered = |room: &abeds_content::Room| {
            offered.values().any(|rooms| rooms.contains(&room.room_id)) || names.contains(&plain(&room.name))
        };
        let unavailable = match content_in(&run, property_id).filter(|_| done) {
            Some(shown) => self.rooms_without(&shown, is_offered).await,
            None => Vec::new(),
        };
        Ok(HotelRooms {
            done,
            rooms: photos
                .into_iter()
                .map(|(room_id, images)| RoomPhotos { room_id, images })
                .collect(),
            unavailable,
            taxes,
        })
    }

    async fn rooms_without(
        &self,
        property_id: &str,
        is_offered: impl Fn(&abeds_content::Room) -> bool,
    ) -> Vec<UnavailableRoom> {
        let found = abeds_content::rooms(property_id, &self.search.amenities(), None).await;
        // The page is worth showing without them, and the failure is logged.
        let (_, rooms) = found.unwrap_or_default();
        let missing = rooms
            .into_iter()
            .filter(|room| !room.name.trim().is_empty() && !is_offered(room));
        missing
            .take(MAX_UNAVAILABLE)
            .map(|room| UnavailableRoom {
                name: room.name.trim().to_owned(),
                room_id: room.room_id,
                images: room.images.into_iter().map(|image| image.url).take(1).collect(),
            })
            .collect()
    }
}

impl HotelPolicies {
    pub(crate) fn of(property: &Property) -> Self {
        Self {
            checkin: property.checkin.clone(),
            checkout: property.checkout.clone(),
            fees: texts(&property.fees),
            policies: texts(&property.policies),
        }
    }
}

/// The property a search shows for a hotel. When the hotel is not among the last results any more, it is the one that
/// was shown before. `None` when the search never had the hotel, or had no content for it.
fn content_in(run: &Run, hotel_id: &str) -> Option<String> {
    run.states().iter().find_map(|state| {
        let hotel = state.outcome()?.hotel(hotel_id)?;
        let is_shown = !hotel.content_property_id.is_empty() && run.view.is_bookable(&hotel, state.at);
        is_shown.then(|| content_of(&hotel).to_owned())
    })
}

async fn nearby(latitude: f64, longitude: f64, country_code: &str) -> Vec<NearbyPlace> {
    let places = regions::near(latitude, longitude, country_code, MAX_NEARBY).await;
    let places = places.unwrap_or_else(|error| {
        tracing::warn!(%error, "the places near a hotel cannot be read");
        Vec::new()
    });
    let place = |place: regions::Nearby| NearbyPlace {
        name: place.name,
        r#type: place.kind,
        latitude: place.latitude,
        longitude: place.longitude,
        distance_m: place.distance.round() as i64,
    };
    places.into_iter().map(place).collect()
}

async fn photos_of(property_id: &str, room_ids: &BTreeSet<String>) -> impl Iterator<Item = (String, Vec<String>)> {
    let room_ids: Vec<&String> = room_ids.iter().collect();
    let photos = rooms::photos(property_id, &room_ids, ROOM_PHOTOS).await;
    let photos = photos.unwrap_or_else(|error| {
        tracing::warn!(%error, property_id, "the photos of rooms cannot be read");
        Default::default()
    });
    photos.into_iter()
}

/// The texts of a supplier's document. Whatever is neither a text nor a list of them has no place on the page.
fn texts(document: &BTreeMap<String, Any>) -> BTreeMap<String, Vec<String>> {
    let lines = |(key, value): (&String, &Any)| {
        let Any::Array(lines) = value else { return None };
        let lines = lines.iter().filter_map(|line| match line {
            Any::String(line) => Some(line.clone()),
            _ => None,
        });
        Some((key.clone(), lines.collect()))
    };
    document.iter().filter_map(lines).collect()
}

/// A room's name for comparing: suppliers differ in capitals and spaces.
fn plain(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    words.join(" ").to_lowercase()
}
