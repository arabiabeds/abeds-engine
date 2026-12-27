//! Reads our content of what the suppliers offered.
//!
//! It runs after the suppliers have answered and asks only for what they offered: the properties and
//! rooms of the offers, and the property a hotel falls back to. A stream reads again before every
//! page, each time only what is new.

use std::future::ready;
use std::sync::Arc;

use abeds_db::{AmenityDictionary, properties, rooms};
use abeds_foundation::error::ApiError;
use abeds_foundation::image_links::ImageLinks;
use futures_util::future::Either;
use hashbrown::HashSet;

use crate::catalogue::{Candidates, Catalogue, Image, Property, Room};
use crate::{Pool, Text, failed};

/// The content of one search, growing with its offers.
pub(crate) struct ContentReader {
    /// What is known so far. A page that is still being made keeps the one it started with.
    pub catalogue: Arc<Catalogue>,
    /// The canonical rooms are needed only where suppliers compete for one: see
    /// [`Catalogue::canonical_room_of`].
    needs_canonical_rooms: bool,
    /// What was offered but not read yet.
    wanted: Offered,
    /// Everything that was ever wanted. We hold no content of some of it, and it is not asked for
    /// twice.
    known: Offered,
    image_links: Option<Arc<ImageLinks>>,
}

#[derive(Default)]
struct Offered {
    properties: HashSet<Text>,
    rooms: HashSet<Text>,
}

impl ContentReader {
    pub fn new(candidates: Arc<Candidates>, needs_canonical_rooms: bool, image_links: Option<Arc<ImageLinks>>) -> Self {
        let catalogue = Catalogue {
            candidates,
            ..Default::default()
        };
        Self {
            catalogue: Arc::new(catalogue),
            needs_canonical_rooms,
            wanted: Offered::default(),
            known: Offered::default(),
            image_links,
        }
    }

    /// Notes what the next read has to bring for these offers.
    pub fn want(&mut self, pool: &Pool) {
        let candidates = &self.catalogue.candidates;
        for (property_id, room_id) in pool.offered() {
            if !self.known.properties.contains(property_id) {
                let hotel = candidates.hotel_of.get(property_id);
                let hotel = hotel.map(|&at| &candidates.hotels[at as usize].hotel_id);
                let fallback = hotel.and_then(|hotel| candidates.fallback_of.get(hotel)).cloned();
                for property_id in fallback.into_iter().chain([property_id.into()]) {
                    if self.known.properties.insert(property_id.clone()) {
                        self.wanted.properties.insert(property_id);
                    }
                }
            }
            if !self.known.rooms.contains(room_id) {
                let room_id: Text = room_id.into();
                self.known.rooms.insert(room_id.clone());
                self.wanted.rooms.insert(room_id);
            }
        }
    }

    /// Reads what is wanted. On two connections, because the properties and the rooms do not depend
    /// on each other.
    pub async fn read(&mut self, amenities: &AmenityDictionary) -> Result<(), ApiError> {
        let property_ids: Vec<Text> = self.wanted.properties.drain().collect();
        let room_ids: Vec<Text> = self.wanted.rooms.drain().collect();
        if property_ids.is_empty() && room_ids.is_empty() {
            return Ok(());
        }
        let properties = async {
            let content = properties::by_ids(&property_ids).await;
            let content = content.map_err(|error| failed("content lookup failed", &error))?;
            let images = properties::images(&property_ids).await;
            let images = images.map_err(|error| failed("content lookup failed", &error))?;
            Ok::<_, ApiError>((content, images))
        };
        let rooms = async {
            let content = rooms::by_ids(&room_ids, amenities).await;
            let content = content.map_err(|error| failed("room lookup failed", &error))?;
            let canonical = if self.needs_canonical_rooms {
                Either::Left(rooms::canonical_ids(&room_ids))
            } else {
                Either::Right(ready(Ok(Default::default())))
            };
            let canonical = canonical.await;
            let canonical = canonical.map_err(|error| failed("room mapping lookup failed", &error))?;
            Ok::<_, ApiError>((content, canonical))
        };
        let ((properties, mut images), (rooms, canonical)) = tokio::try_join!(properties, rooms)?;

        let catalogue = Arc::make_mut(&mut self.catalogue);
        for property in properties {
            let images = images.remove(&property.property_id).unwrap_or_default();
            let property = to_property(property, images, self.image_links.as_deref());
            catalogue.properties.insert(property.property_id.clone(), property);
        }
        for room in rooms {
            // A supplier's room id need not be unique. The room we know by it can belong to a hotel
            // nobody searched for, and then it says nothing about this one.
            if catalogue.candidates.hotel_of.contains_key(&*room.property_id) {
                catalogue.rooms.insert(room.room_id.as_str().into(), to_room(room));
            }
        }
        let canonical = canonical
            .into_iter()
            .map(|(source, canonical)| (source.into(), canonical.into()));
        catalogue.canonical_room_of.extend(canonical);
        Ok(())
    }
}

fn to_property(property: properties::Property, images: Vec<properties::Image>, links: Option<&ImageLinks>) -> Property {
    let image = |image: properties::Image| Image {
        url: links.map_or(image.url.as_str().into(), |links| links.link(&image.url).into()),
        caption: image.caption.into(),
        hero: image.hero,
        category: image.category.into(),
    };
    Property {
        property_id: property.property_id.into(),
        name: property.name.into(),
        category_name: property.category_name.into(),
        address: property.address.into(),
        city: property.city.into(),
        country_code: property.country_code.into(),
        latitude: property.latitude,
        longitude: property.longitude,
        star: property.star,
        amenity_names: property.amenity_names,
        images: images.into_iter().map(image).collect(),
    }
}

fn to_room(room: rooms::Room) -> Room {
    Room {
        property_id: room.property_id.into(),
        name: room.name.into(),
        category: room.category.into(),
        bed_summary: room.bed_summary.into(),
        max_occupancy: room.max_occupancy,
        view_type: room.view_type.into(),
        tags: room.tags.into_iter().map(Text::from).collect(),
        amenity_names: room.amenity_names,
    }
}
