//! `own_portal.rooms` with their tags, and the canonical rooms they belong to.
//!
//! A search reads the rooms it has offers for ([`by_ids`]). The content pages show the rooms of one
//! property with everything we know: [`of_property`], and [`in_document`] for what only the
//! supplier's own document has, such as the images.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use abeds_foundation::decode::decode;
use laravel::Result;
use laravel::db::{self, FromRow as _};
use serde::Deserialize;

use crate::amenities::{self, AmenityDictionary};
use crate::properties::{Image, StoredImage, read_images, to_images};
use crate::text_array::TextArray;

/// A supplier's room as that supplier describes it, and what our tagger made of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Room {
    pub property_id: String,
    pub room_id: String,
    pub name: String,
    pub category: String,
    pub bed_summary: String,
    /// 0 means unknown.
    pub max_occupancy: u32,
    pub view_type: String,
    /// What a guest reads on the room, sorted and each once.
    pub tags: Vec<String>,
    /// In the supplier's wording, sorted.
    pub amenity_names: Vec<Arc<str>>,
}

#[derive(db::FromRow)]
struct Row {
    property_id: String,
    room_id: String,
    name: String,
    category: String,
    bed_summary: String,
    max_occupancy: i32,
    view_type: String,
    has_balcony: bool,
    has_kitchen: bool,
    has_wifi: bool,
    is_non_smoking: bool,
    #[db(json)]
    amenity_ids: Option<Vec<i32>>,
    amenities: Option<String>,
    occupancy: Option<String>,
}

// A macro instead of a constant, because `concat!` takes literals only and a statement must be static
// text. The documents are read only for the rooms that still need them.
macro_rules! select_rooms {
    ($more:literal, $which:literal) => {
        concat!(
            "SELECT r.property_id, r.room_id, r.name, coalesce(rt.room_category, '') AS category,
                    coalesce(rt.bed_summary, '') AS bed_summary, coalesce(rt.max_occupancy, 0) AS max_occupancy,
                    coalesce(rt.view_type, '') AS view_type, coalesce(rt.has_balcony, false) AS has_balcony,
                    coalesce(rt.has_kitchen, false) AS has_kitchen, coalesce(rt.has_wifi, false) AS has_wifi,
                    coalesce(rt.is_non_smoking, false) AS is_non_smoking,
                    to_jsonb(r.amenity_ids) AS amenity_ids,
                    CASE WHEN r.amenity_ids IS NULL THEN r.amenities::text END AS amenities,
                    CASE WHEN coalesce(rt.max_occupancy, 0) = 0 THEN r.occupancy::text END AS occupancy",
            $more,
            " FROM own_portal.rooms r
              LEFT JOIN own_portal.room_tags rt ON rt.room_id = r.room_id
              WHERE ",
            $which,
            " ORDER BY r.property_id, r.room_id"
        )
    };
}

/// The rooms with these ids, by property and room.
pub async fn by_ids<T: AsRef<str>>(room_ids: &[T], dictionary: &AmenityDictionary) -> Result<Vec<Room>> {
    let select = db::default_connection()?.query(select_rooms!("", "r.room_id = ANY($1::text[])"));
    let rows: Vec<Row> = select.bind(&TextArray(room_ids)).select_as().await?;
    learn(&rows, dictionary).await?;
    Ok(rows.into_iter().map(|row| room(row, dictionary)).collect())
}

/// Once for all rooms, and only when their rows are read: a second connection asked for while the
/// first one is still held can wait forever when every search does the same.
async fn learn(rows: &[Row], dictionary: &AmenityDictionary) -> Result<()> {
    let ids = rows.iter().filter_map(|row| row.amenity_ids.as_deref()).flatten();
    let unknown = dictionary.unknown(ids.copied());
    dictionary.learn(unknown).await
}

/// A room with everything a page about it shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Detail {
    pub room_id: String,
    pub name: String,
    /// As the supplier wrote it, which can be HTML.
    pub overview: String,
    pub bed_group: String,
    pub bed_summary: String,
    /// 0 means unknown, here and for the next two.
    pub max_occupancy: u32,
    pub max_adults: u32,
    pub max_children: u32,
    pub area_sq_m: Option<f64>,
    pub area_sq_ft: Option<f64>,
    pub category: String,
    pub view_type: String,
    pub bathroom_type: String,
    /// In the supplier's wording, sorted.
    pub amenity_names: Vec<Arc<str>>,
    /// See [`Room::tags`].
    pub tags: Vec<String>,
    pub images: Vec<Image>,
}

/// The rooms of a property, by id and without images.
pub async fn of_property(property_id: &str, dictionary: &AmenityDictionary) -> Result<Vec<Detail>> {
    #[derive(db::FromRow)]
    struct More {
        max_adults: i32,
        max_children: i32,
        bathroom_type: String,
        area_sq_m: Option<f64>,
        area_sq_ft: Option<f64>,
        descriptions: Option<String>,
        bed_groups: Option<String>,
    }

    let select = select_rooms!(
        ", coalesce(rt.max_adults, 0) AS max_adults, coalesce(rt.max_children, 0) AS max_children,
           coalesce(rt.bathroom_type, '') AS bathroom_type, r.area_sq_m::float8 AS area_sq_m,
           r.area_sq_ft::float8 AS area_sq_ft, r.descriptions::text AS descriptions,
           r.bed_groups::text AS bed_groups",
        "r.property_id = $1"
    );
    let rows = db::default_connection()?
        .query(select)
        .bind(property_id)
        .select()
        .await?;
    let more: Vec<More> = rows.iter().map(More::from_row).collect::<Result<_>>()?;
    let rows: Vec<Row> = rows.iter().map(Row::from_row).collect::<Result<_>>()?;
    learn(&rows, dictionary).await?;

    let detail = |(row, more): (Row, More)| {
        let (adults, children) = match &row {
            Row {
                max_occupancy: 0,
                occupancy,
                ..
            } => {
                let most = occupancy.as_deref().map(most_guests).unwrap_or_default();
                (most.adults, most.children)
            }
            _ => (more.max_adults.into(), more.max_children.into()),
        };
        let bed_group = more.bed_groups.as_deref().map(first_bed_group).unwrap_or_default();
        let descriptions: Descriptions = read(more.descriptions.as_deref());
        let room = room(row, dictionary);
        Detail {
            room_id: room.room_id,
            name: room.name,
            overview: descriptions.overview,
            bed_summary: or(room.bed_summary, &bed_group),
            bed_group,
            max_occupancy: room.max_occupancy,
            max_adults: count(adults),
            max_children: count(children),
            area_sq_m: more.area_sq_m,
            area_sq_ft: more.area_sq_ft,
            category: room.category,
            view_type: room.view_type,
            bathroom_type: more.bathroom_type,
            amenity_names: room.amenity_names,
            tags: room.tags,
            images: Vec::new(),
        }
    };
    Ok(rows.into_iter().zip(more).map(detail).collect())
}

/// The rooms of a supplier's whole document, by their ids. One room that cannot be read leaves the
/// document without any.
pub fn in_document(document: &str) -> BTreeMap<String, Detail> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Document {
        rooms: BTreeMap<String, Stored>,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Stored {
        id: String,
        name: String,
        descriptions: Descriptions,
        bed_groups: BTreeMap<String, BedGroup>,
        occupancy: Occupancy,
        amenities: BTreeMap<String, amenities::Entry>,
        images: Vec<StoredImage>,
        area: Area,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Area {
        square_meters: Option<f64>,
        square_feet: Option<f64>,
    }

    let room = |(key, room): (String, Stored)| {
        let room_id = or(room.id, &key);
        let bed_group = smallest(room.bed_groups);
        let names = room.amenities.into_values().map(|amenity| Arc::from(amenity.name));
        let mut amenity_names: Vec<Arc<str>> = names.filter(|name: &Arc<str>| !name.is_empty()).collect();
        amenity_names.sort_unstable();
        let detail = Detail {
            room_id: room_id.clone(),
            name: room.name,
            overview: room.descriptions.overview,
            bed_summary: bed_group.clone(),
            bed_group,
            max_occupancy: count(room.occupancy.max_allowed.total),
            max_adults: count(room.occupancy.max_allowed.adults),
            max_children: count(room.occupancy.max_allowed.children),
            area_sq_m: room.area.square_meters,
            area_sq_ft: room.area.square_feet,
            amenity_names,
            images: to_images(room.images),
            ..Default::default()
        };
        (room_id, detail)
    };
    let document: Document = read(Some(document));
    document.rooms.into_iter().map(room).collect()
}

/// The addresses of the first photos of each of these rooms, by room id. A room of another property, or one whose
/// supplier sent no photos, is left out.
///
/// Only `each` photos leave the database, because the document of a large hotel has thousands of them.
pub async fn photos<T: AsRef<str>>(
    property_id: &str,
    room_ids: &[T],
    each: u64,
) -> Result<HashMap<String, Vec<String>>> {
    let (room_ids, each) = (TextArray(room_ids), each as i64);
    let rooms: Vec<(String, Option<String>)> = db::query!(
        "SELECT r.key, (SELECT jsonb_agg(photo) FROM (
                    SELECT photo FROM jsonb_array_elements(
                        CASE WHEN jsonb_typeof(r.value->'images') = 'array' THEN r.value->'images' ELSE '[]' END
                    ) photo LIMIT {each}) first)::text
         FROM own_portal.properties p, jsonb_each(
             CASE WHEN jsonb_typeof(p.raw_payload->'rooms') = 'object' THEN p.raw_payload->'rooms' ELSE '{{}}' END
         ) r
         WHERE p.property_id = {property_id} AND r.key = ANY({room_ids}::text[])"
    )
    .select_as()
    .await?;
    let photos = |(room_id, images): (String, Option<String>)| {
        let urls: Vec<String> = read_images(&images?).into_iter().map(|image| image.url).collect();
        (!urls.is_empty()).then_some((room_id, urls))
    };
    Ok(rooms.into_iter().filter_map(photos).collect())
}

/// The canonical room of each supplier room that has one. A room without one stays on its own in the
/// answer.
pub async fn canonical_ids<T: AsRef<str>>(room_ids: &[T]) -> Result<HashMap<String, String>> {
    #[derive(db::FromRow)]
    struct Row {
        source_room_id: String,
        room_id: String,
    }

    let room_ids = TextArray(room_ids);
    let rows: Vec<Row> = db::query!(
        "SELECT source_room_id, room_id FROM own_portal.hotel_room_members
         WHERE source_room_id = ANY({room_ids}::text[])"
    )
    .select_as()
    .await?;
    Ok(rows.into_iter().map(|row| (row.source_room_id, row.room_id)).collect())
}

fn room(row: Row, dictionary: &AmenityDictionary) -> Room {
    Room {
        tags: tags(&row),
        amenity_names: match &row.amenity_ids {
            Some(ids) => dictionary.names(ids),
            None => row.amenities.as_deref().map(amenities::names).unwrap_or_default(),
        },
        max_occupancy: match u32::try_from(row.max_occupancy) {
            Ok(0) | Err(_) => count(row.occupancy.as_deref().map(most_guests).unwrap_or_default().total),
            Ok(known) => known,
        },
        property_id: row.property_id,
        room_id: row.room_id,
        name: row.name,
        category: row.category,
        bed_summary: row.bed_summary,
        view_type: row.view_type,
    }
}

/// What the room has, and never what it lacks. Of two that differ only in case the first one stays.
fn tags(row: &Row) -> Vec<String> {
    let has = [
        (row.has_wifi, "Free WiFi"),
        (row.has_balcony, "Balcony"),
        (row.has_kitchen, "Kitchen"),
        (row.is_non_smoking, "Non-Smoking"),
    ];
    let has = has.into_iter().filter_map(|(has, label)| has.then_some(label));
    let is = [&row.category, &row.bed_summary, &row.view_type].map(|text| text.trim());

    let mut tags: Vec<&str> = has.chain(is).filter(|tag| !tag.is_empty()).collect();
    tags.sort_unstable();
    let mut seen = HashSet::new();
    tags.retain(|tag| seen.insert(tag.to_lowercase()));
    tags.into_iter().map(str::to_owned).collect()
}

/// How many guests the supplier's own document allows; 0 where it does not say.
fn most_guests(document: &str) -> MaxAllowed {
    let occupancy: Occupancy = read(Some(document));
    occupancy.max_allowed
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Occupancy {
    max_allowed: MaxAllowed,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct MaxAllowed {
    total: i64,
    adults: i64,
    children: i64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Descriptions {
    overview: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct BedGroup {
    description: String,
}

fn first_bed_group(document: &str) -> String {
    smallest(read(Some(document)))
}

/// One of the beds a guest can choose from, always the same one.
fn smallest(groups: BTreeMap<String, BedGroup>) -> String {
    let described = groups.into_values().map(|group| group.description);
    described.filter(|text| !text.is_empty()).min().unwrap_or_default()
}

/// A stored document, or nothing when it is missing or of another shape.
fn read<T: for<'de> Deserialize<'de> + Default>(document: Option<&str>) -> T {
    document
        .and_then(|document| decode(document.as_bytes()).ok())
        .unwrap_or_default()
}

fn count(guests: i64) -> u32 {
    guests.try_into().unwrap_or_default()
}

fn or(text: String, other: &str) -> String {
    if text.is_empty() { other.to_owned() } else { text }
}
