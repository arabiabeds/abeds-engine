//! From the place a caller names to a list of our hotels.
//!
//! ```text
//! ids        our hotels, or those behind supplier properties
//! a point    the hotels around it
//! a viewport the hotels in it
//! a region   the hotels of its destination: in the outline, or around the centre
//! a name     what it names: a region, a city or a property; else whatever is called like it
//! ```
//!
//! A region that is asked for by its id is answered as asked or refused. One that only came out of a
//! name is a guess, so when we hold no hotels for it the name is looked for in the names of
//! properties and cities.

use std::sync::Arc;
use std::time::Duration;

use abeds_db::destinations::{self, NamedPlace, Shape};
use abeds_db::hotels::{self, Cap, Hotel};
use abeds_db::properties::{self, Named};
use abeds_foundation::error::ApiError;
use jiff::Timestamp;
use serde::Serialize;
use tokio::time::Instant;

use crate::candidate_cache::{CandidateCache, Key, PlaceKey, Selected};
use crate::catalogue::Candidate;
use crate::failed;
use crate::request::{Filters, Place, Request};
use crate::run::Narrowing;

/// What an answer says about where it looked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Destination {
    /// `region`, `geo`, `bbox`, `property_ids` or `text`.
    pub kind: &'static str,
    pub label: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub region_id: String,
}

/// The hotels of a place.
pub(crate) struct Found {
    pub selected: Selected,
    pub destination: Destination,
    /// The filters that took part in the choice, when some did.
    pub narrowing: Option<Narrowing>,
}

impl Found {
    fn new(kind: &'static str, label: impl Into<String>, selected: Selected) -> Self {
        Self {
            selected,
            destination: Destination {
                kind,
                label: label.into(),
                region_id: String::new(),
            },
            narrowing: None,
        }
    }

    fn in_region(region_id: String, label: String, selected: Selected) -> Self {
        let mut found = Self::new("region", label, selected);
        found.destination.region_id = region_id;
        found
    }

    /// The traveller named one hotel and not a destination.
    pub fn is_one_hotel(&self) -> bool {
        self.destination.kind == "property_ids" && self.selected.hotels.len() == 1
    }
}

/// Looks for the hotels of one search.
pub(crate) struct Finder<'a> {
    pub request: &'a Request,
    pub cap: Cap,
    /// The suppliers the caller is limited to. A hotel that none of them sells does not take a place
    /// under the cap.
    pub suppliers: Option<&'a [String]>,
    pub cache: &'a CandidateCache,
    pub now: Timestamp,
    /// How long it took to find out which place was meant.
    pub resolving: Duration,
    /// How long it took to read its hotels.
    pub selecting: Duration,
}

type Result<T> = std::result::Result<T, ApiError>;

/// The two ways a region cannot be answered.
enum NoRegion {
    Unknown,
    /// We hold neither an outline nor a centre of it.
    NoGeography,
}

impl Finder<'_> {
    pub async fn find(&mut self) -> Result<Found> {
        match self.request.place() {
            Place::Properties(ids) => {
                let label = match ids {
                    [id] => id.clone(),
                    ids => format!("{} properties", ids.len()),
                };
                Ok(Found::new("property_ids", label, self.by_ids(ids).await?))
            }
            Place::Around(around) => {
                let (latitude, longitude, radius_km) = (around.latitude, around.longitude, around.radius_km);
                let radius_m = radius_km * 1000.0;
                let key = PlaceKey::Around([latitude, longitude, radius_m].map(f64::to_bits));
                let read = hotels::near_point(latitude, longitude, radius_m, self.cap, self.suppliers);
                let selected = self.cached(key, async { read.await.map(from_place) }).await?;
                let label = format!("{latitude:.4}, {longitude:.4} ({radius_km:.0} km)");
                Ok(Found::new("geo", label, selected))
            }
            Place::Viewport(viewport) => {
                let (south, west, north, east) = (viewport.south, viewport.west, viewport.north, viewport.east);
                let key = PlaceKey::Viewport([south, west, north, east].map(f64::to_bits));
                let read = hotels::in_viewport(south, west, north, east, self.cap, self.suppliers);
                let selected = self.cached(key, async { read.await.map(from_place) }).await?;
                let label = format!("map area ({south:.4}, {west:.4} - {north:.4}, {east:.4})");
                Ok(Found::new("bbox", label, selected))
            }
            Place::Region(region_id) => match self.in_region(region_id).await? {
                Ok((label, selected)) => Ok(Found::in_region(region_id.to_owned(), label, selected)),
                Err(NoRegion::Unknown) => {
                    let message = format!("region {region_id} is not a destination we know");
                    Err(ApiError::not_found(message).with_field("region_id"))
                }
                Err(NoRegion::NoGeography) => Err(ApiError::invalid(format!(
                    "region {region_id} has no geography yet, so it cannot be searched: we hold neither an outline \
                     nor a centre point for it. Search a city, a neighbourhood or a geo point instead."
                ))
                .with_field("region_id")),
            },
            Place::Text(text) => self.by_name(text).await,
        }
    }

    async fn by_name(&mut self, text: &str) -> Result<Found> {
        let started = Instant::now();
        let named = destinations::find_by_name(text).await;
        self.resolving += started.elapsed();
        let named = named.map_err(|error| failed("destination lookup failed", &error))?;

        match named {
            Some(NamedPlace::Region { region_id, label }) => match self.in_region(&region_id).await? {
                Ok((_, selected)) if !selected.hotels.is_empty() => {
                    return Ok(Found::in_region(region_id, label, selected));
                }
                _ => tracing::info!(
                    region_id,
                    text,
                    "a named region has no hotels, looking for the name instead"
                ),
            },
            Some(NamedPlace::City { city, label }) => {
                let selected = self.named(&city, "").await?;
                if !selected.hotels.is_empty() {
                    return Ok(self.narrowed(label, selected));
                }
            }
            Some(NamedPlace::Property { property_id, label }) => {
                let selected = self.by_ids(&[property_id]).await?;
                if !selected.hotels.is_empty() {
                    return Ok(Found::new("property_ids", label, selected));
                }
            }
            None => {}
        }

        let mut selected = self.named("", text).await?;
        if selected.hotels.is_empty() {
            selected = self.named(text, "").await?;
        }
        Ok(self.narrowed(text, selected))
    }

    fn narrowed(&self, label: impl Into<String>, selected: Selected) -> Found {
        Found {
            narrowing: Some(Narrowing::of(&self.request.filters)),
            ..Found::new("text", label, selected)
        }
    }

    async fn by_ids(&mut self, ids: &[String]) -> Result<Selected> {
        let started = Instant::now();
        let hotels = hotels::by_ids(ids, self.cap, self.suppliers).await;
        self.selecting += started.elapsed();
        let hotels = hotels.map_err(|error| failed("candidate lookup failed", &error))?;
        Ok(Selected {
            is_truncated: hotels.len() >= self.cap.get(),
            hotels: candidates(hotels),
        })
    }

    async fn in_region(&mut self, region_id: &str) -> Result<std::result::Result<(String, Selected), NoRegion>> {
        let started = Instant::now();
        let destination = destinations::of_region(region_id).await;
        self.resolving += started.elapsed();
        let destination = destination.map_err(|error| failed("candidate lookup failed", &error))?;
        let Some(destination) = destination else {
            return Ok(Err(NoRegion::Unknown));
        };
        let Some(shape) = destination.shape else {
            return Ok(Err(NoRegion::NoGeography));
        };
        let selected = self.in_destination(destination.destination_id, shape).await?;
        Ok(Ok((destination.label, selected)))
    }

    async fn in_destination(&mut self, id: String, shape: Shape) -> Result<Selected> {
        let key = PlaceKey::Destination { id: id.clone(), shape };
        let (cap, suppliers) = (self.cap, self.suppliers);
        let read = async { hotels::in_destination(&id, shape, cap, suppliers).await.map(from_place) };
        self.cached(key, read).await
    }

    /// The hotels of the properties in a city, or with a text in their name. The filters that can use
    /// an index narrow the choice, so that the cap does not cut off what the caller wants.
    async fn named(&mut self, city: &str, name_contains: &str) -> Result<Selected> {
        let Filters {
            star_min,
            star_max,
            country_code,
            city: only_city,
            name_contains: only_name,
            ..
        } = &self.request.filters;
        let or = |own: &str, filter: &str| if own.is_empty() { filter } else { own }.to_owned();
        let (city, name_contains) = (or(city, only_city), or(name_contains, only_name));
        let key = PlaceKey::Named {
            city: city.clone(),
            country_code: country_code.clone(),
            name_contains: name_contains.clone(),
            star_min: star_min.map(f64::to_bits),
            star_max: star_max.map(f64::to_bits),
        };
        let named = Named {
            city: &city,
            country_code,
            name_contains: &name_contains,
            star_min: *star_min,
            star_max: *star_max,
            suppliers: self.suppliers,
        };
        let (cap, suppliers) = (self.cap, self.suppliers);
        let read = async {
            let ids = properties::ids_of(&named, cap).await?;
            if ids.is_empty() {
                return Ok(Selected::default());
            }
            let hotels = hotels::of_properties(&ids, suppliers).await?;
            // Two properties of one hotel are one row, so only the number of properties tells whether
            // something was cut off.
            Ok(Selected {
                hotels: candidates(hotels),
                is_truncated: ids.len() >= cap.get(),
            })
        };
        self.cached(key, read).await
    }

    async fn cached(
        &mut self,
        place: PlaceKey,
        read: impl Future<Output = abeds_db::Result<Selected>>,
    ) -> Result<Selected> {
        let key = Key {
            place,
            cap: self.cap,
            suppliers: self.suppliers.map(<[String]>::to_vec),
        };
        if let Some(selected) = self.cache.get(&key, self.now) {
            return Ok(selected);
        }
        let started = Instant::now();
        let selected = read.await;
        self.selecting += started.elapsed();
        let selected = selected.map_err(|error| failed("candidate lookup failed", &error))?;
        self.cache.put(key, selected.clone(), self.now);
        Ok(selected)
    }
}

fn from_place(selection: hotels::Selection) -> Selected {
    Selected {
        is_truncated: selection.inside > selection.hotels.len(),
        hotels: candidates(selection.hotels),
    }
}

fn candidates(hotels: Vec<Hotel>) -> Arc<[Candidate]> {
    let candidate = |hotel: Hotel| Candidate {
        hotel_id: hotel.hotel_id.into(),
        name: hotel.name.into(),
        city: hotel.city.into(),
        country_code: hotel.country_code.into(),
        latitude: hotel.latitude,
        longitude: hotel.longitude,
        star_rating: hotel.star_rating,
    };
    hotels.into_iter().map(candidate).collect()
}
