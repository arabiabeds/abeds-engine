//! Hotel content: what one supplier says about one of its properties, and what a destination field suggests.
//!
//! Content of two suppliers is never mixed, so everything in an answer is of the property it names. A
//! search names our own hotels, though, and clients come back with those ids: such an id stands for the
//! property the hotel presents.
//!
//! Most of a property is in columns of our database. What we never took out of the supplier's document
//! (images, stay terms, and the rooms that were never imported) is read from there for each answer.
//!
//! The partner API and the retail site both read content here. An error says which step failed, and the
//! rest of it is only in our log.

mod html;
mod stay;
mod suggest;
mod types;

use std::cmp::Ordering;

use abeds_db::properties;
use abeds_db::{AmenityDictionary, hotels, rooms};
use abeds_foundation::error::{ApiError, Code};
use abeds_foundation::image_links::ImageLinks;
use abeds_search::amenity;

pub use suggest::suggest;
pub use types::{Amenity, CheckinTerms, CheckoutTerms, Image, Property, PropertySummary, Room, Suggestion};

/// What a room takes when nobody says.
const USUAL_GUESTS: i64 = 2;

/// A supplier's text for a guest as plain text, one entry a line and without empty ones.
#[must_use]
pub fn plain_lines(html: &str) -> Vec<String> {
    html::lines(html)
}

/// Whether Expedia states this property. Only the ids of the others name their supplier.
#[must_use]
pub fn is_expedia(property_id: &str) -> bool {
    !property_id.is_empty() && !property_id.contains(':')
}

/// Everything we hold about the property `id` stands for. With `links` its images are named by our own
/// addresses, else by the supplier's. The time it took is for the caller to fill in.
pub async fn property(
    id: &str,
    dictionary: &AmenityDictionary,
    links: Option<&ImageLinks>,
) -> Result<Property, ApiError> {
    let (_, found) = known(id, properties::detail).await?;
    let rooms = rooms_of(&found.summary.property_id, &found.document, dictionary, links).await?;

    let hero = found.images.iter().find(|image| image.hero).or(found.images.first());
    let hero_image = hero.map(|image| image.url.clone()).unwrap_or_default();
    let summary = summary(found.summary, hero_image, links);
    let (checkin, checkout) = stay::terms(&summary, &found.document);
    let themes = amenity::themes(found.amenities.values(), &summary.category_name, summary.star_rating);
    // There are no rates here, so only the star can say something about the hotel.
    let tags = amenity::hotel_tags(summary.star_rating, 0.0, false, false);
    let mut amenities: Vec<Amenity> = found
        .amenities
        .into_iter()
        .map(|(code, name)| Amenity {
            code,
            icon: amenity::key(&name).unwrap_or(amenity::FALLBACK).to_owned(),
            name,
        })
        .collect();
    amenities.sort_unstable_by(by_name);
    Ok(Property {
        images: images(found.images, links),
        amenities,
        themes: themes.into_iter().map(str::to_owned).collect(),
        property_tags: tags.into_iter().map(str::to_owned).collect(),
        rooms,
        checkin_instructions: stay::instructions(&summary, found.policies.get("checkin"), &checkin),
        policies: html::document(found.policies),
        fees: html::document(found.fees),
        spoken_languages: found.spoken_languages,
        catalog_hotel_id: None,
        execution_time_ms: 0,
        checkin,
        checkout,
        summary,
    })
}

/// The rooms of the property `id` stands for, with the id of that property.
pub async fn rooms(
    id: &str,
    dictionary: &AmenityDictionary,
    links: Option<&ImageLinks>,
) -> Result<(String, Vec<Room>), ApiError> {
    let (property_id, document) = known(id, properties::document).await?;
    let rooms = rooms_of(&property_id, &document, dictionary, links).await?;
    Ok((property_id, rooms))
}

/// The rooms we imported, with what is missing filled in from the document. When we imported none,
/// the rooms of the document.
async fn rooms_of(
    property_id: &str,
    document: &str,
    dictionary: &AmenityDictionary,
    links: Option<&ImageLinks>,
) -> Result<Vec<Room>, ApiError> {
    let room = |detail| room(detail, links);
    let imported = rooms::of_property(property_id, dictionary).await;
    let imported = imported.map_err(|error| failed("room lookup failed", &error))?;
    let mut sent = rooms::in_document(document);
    let mut rooms: Vec<Room> = if imported.is_empty() {
        sent.into_values().map(room).collect()
    } else {
        let filled = |imported: rooms::Detail| match sent.remove(&imported.room_id) {
            Some(sent) => fill(room(imported), room(sent)),
            None => room(imported),
        };
        imported.into_iter().map(filled).collect()
    };
    for room in &mut rooms {
        if room.max_occupancy == 0 {
            room.max_occupancy = USUAL_GUESTS;
        }
    }
    Ok(rooms)
}

/// Where the property `id` stands for is, as latitude and longitude, when somebody knows.
pub async fn position(id: &str) -> Result<Option<(f64, f64)>, ApiError> {
    let (_, position) = known(id, properties::position).await?;
    Ok(position)
}

/// The document a supplier sent for a property, unchanged.
pub async fn document(id: &str) -> Result<String, ApiError> {
    let (_, document) = known(id, properties::document).await?;
    Ok(if document.is_empty() { "{}".to_owned() } else { document })
}

/// Logs what went wrong and tells the caller only which step it was.
pub fn failed(step: &str, error: &abeds_db::Error) -> ApiError {
    tracing::error!(%error, "{step}");
    ApiError::new(Code::Internal, format!("{step}; check the server logs for details"))
}

/// Reads something of the property `id` names, and says which property that is. Our own hotels are
/// asked about only when no property has the id.
async fn known<T>(id: &str, read: impl AsyncFn(&str) -> abeds_db::Result<Option<T>>) -> Result<(String, T), ApiError> {
    let lost = |error| failed("property lookup failed", &error);
    if let Some(found) = read(id).await.map_err(lost)? {
        return Ok((id.to_owned(), found));
    }
    if let Some(property_id) = hotels::presented_property(id).await.map_err(lost)?
        && let Some(found) = read(&property_id).await.map_err(lost)?
    {
        return Ok((property_id, found));
    }
    Err(ApiError::not_found(format!("property {id} was not found")))
}

/// A property as a list shows it.
pub fn summary(property: properties::Summary, hero_image: String, links: Option<&ImageLinks>) -> PropertySummary {
    PropertySummary {
        property_id: property.property_id,
        name: property.name,
        category_id: property.category_id,
        category_name: property.category_name,
        address: property.address,
        city: property.city,
        state_province: property.state_province,
        postal_code: property.postal_code,
        country_code: property.country_code,
        latitude: property.latitude,
        longitude: property.longitude,
        star_rating: property.star.unwrap_or_default(),
        hero_image: linked(hero_image, links),
        phone: property.phone,
        checkin_begin: property.checkin_begin,
        checkin_end: property.checkin_end,
        checkout_time: property.checkout_time,
        chain_name: property.chain_name,
        brand_name: property.brand_name,
    }
}

fn linked(address: String, links: Option<&ImageLinks>) -> String {
    links.map(|links| links.link(&address)).unwrap_or(address)
}

fn images(images: Vec<properties::Image>, links: Option<&ImageLinks>) -> Vec<Image> {
    let image = |image: properties::Image| Image {
        url: linked(image.url, links),
        caption: image.caption,
        hero: image.hero,
        category: image.category,
    };
    images.into_iter().map(image).collect()
}

fn room(room: rooms::Detail, links: Option<&ImageLinks>) -> Room {
    let named = room.amenity_names.iter().map(|name| amenity::amenity(name));
    let mut amenities: Vec<Amenity> = named.map(|amenity| Amenity::from(&amenity)).collect();
    amenities.sort_unstable_by(by_name);
    amenities.dedup_by(|a, b| by_name(a, b).is_eq());
    Room {
        room_id: room.room_id,
        name: room.name,
        overview: html::lines(&room.overview).join("\n"),
        bed_group: room.bed_group,
        bed_summary: room.bed_summary,
        max_occupancy: room.max_occupancy.into(),
        max_adults: room.max_adults.into(),
        max_children: room.max_children.into(),
        area_sq_m: room.area_sq_m,
        area_sq_ft: room.area_sq_ft,
        room_category: room.category,
        view_type: room.view_type,
        bathroom_type: room.bathroom_type,
        amenities,
        tags: room.tags,
        images: images(room.images, links),
    }
}

/// Fills what we do not know of a room with what the supplier's document says.
fn fill(room: Room, sent: Room) -> Room {
    let text = |own: String, sent: String| if own.is_empty() { sent } else { own };
    let number = |own, sent| if own == 0 { sent } else { own };
    Room {
        overview: text(room.overview, sent.overview),
        bed_group: text(room.bed_group, sent.bed_group),
        bed_summary: text(room.bed_summary, sent.bed_summary),
        max_occupancy: number(room.max_occupancy, sent.max_occupancy),
        max_adults: number(room.max_adults, sent.max_adults),
        max_children: number(room.max_children, sent.max_children),
        area_sq_m: room.area_sq_m.or(sent.area_sq_m),
        area_sq_ft: room.area_sq_ft.or(sent.area_sq_ft),
        amenities: if room.amenities.is_empty() {
            sent.amenities
        } else {
            room.amenities
        },
        images: sent.images,
        ..room
    }
}

fn by_name(a: &Amenity, b: &Amenity) -> Ordering {
    (&a.name, &a.code).cmp(&(&b.name, &b.code))
}
