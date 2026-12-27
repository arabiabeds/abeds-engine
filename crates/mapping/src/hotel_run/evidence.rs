//! What is known beside the rows of the hotels, as the scorer reads it: about the whole catalogue, and about single
//! properties.

use std::collections::BTreeSet;

use abeds_db::property_evidence::{self, NamedRoom, Place};
use abeds_db::{Result, catalogue_facts};
use abeds_matching::geo::CoordKey;
use abeds_matching::room_list::{ListedRoom, parse_rooms};
use abeds_matching::{
    Building, Candidate, Catalogue, CityPairs, CitySpellings, PageEvidence, PlaceRef, PlaceSource, PlaceStatus,
};

/// A supplier lists a hotel once, so a number on two of its properties belongs to neither of them.
const PROPERTIES_OF_A_SWITCHBOARD: i64 = 2;
/// Four suppliers that all have the number of one hotel are no switchboard yet.
const PHONE_OWNERS_MAX: i64 = 4;
/// Two properties of a supplier on one spot can be a building with two hotels. Three are the middle of a town.
const PROPERTIES_OF_A_STAMPED_PLACE: i64 = 3;
/// The suppliers of one hotel may all show the same photo of it. More properties than that show a stock photo.
const PHOTO_OWNERS_MAX: i64 = 3;
/// How many properties one statement asks for.
const CHUNK: usize = 5_000;

/// Reads what the whole catalogue says. It takes a while and does not change while a run works.
pub(super) async fn of_the_catalogue() -> Result<Catalogue> {
    let phones = catalogue_facts::shared_phones(PROPERTIES_OF_A_SWITCHBOARD, PHONE_OWNERS_MAX).await?;
    let cities = catalogue_facts::city_names().await?.into_iter();
    let cities = cities.map(|(a, b, hotels)| CitySpellings {
        a,
        b,
        hotels: hotels.unsigned_abs(),
    });
    let places = catalogue_facts::stamped_places(PROPERTIES_OF_A_STAMPED_PLACE).await?;
    let places = places
        .into_iter()
        .map(|(latitude, longitude)| CoordKey { latitude, longitude });
    let photos = catalogue_facts::generic_photos(PHOTO_OWNERS_MAX).await?;
    Ok(Catalogue {
        shared_phones: phones.into_iter().collect(),
        suspect_coords: places.collect(),
        city_pairs: CityPairs::learn(&Vec::from_iter(cities)),
        generic_images: photos.into_iter().map(i64::cast_unsigned).collect(),
    })
}

/// Reads what is known about these properties.
pub(super) async fn of_properties(properties: Vec<&Candidate>) -> Result<PageEvidence> {
    let ids: BTreeSet<&str> = properties
        .iter()
        .map(|property| property.property_id.as_str())
        .collect();
    let mut evidence = PageEvidence::default();
    for ids in Vec::from_iter(ids).chunks(CHUNK) {
        for (property_id, photo) in property_evidence::photos(ids).await? {
            evidence
                .images
                .entry(property_id)
                .or_default()
                .push(photo.cast_unsigned());
        }
        for place in property_evidence::places(ids).await? {
            if let Some(found) = place_ref(&place) {
                evidence.places.entry(place.property_id).or_default().push(found);
            }
        }
        for building in property_evidence::buildings(ids).await? {
            let found = Building {
                source: building.source,
                id: building.building_id,
                complex: building.is_shared,
            };
            evidence.buildings.insert(building.property_id, found);
        }
        for rooms in property_evidence::named_rooms(ids)
            .await?
            .chunk_by(|a, b| a.property_id == b.property_id)
        {
            let keys = parse_rooms(&Vec::from_iter(rooms.iter().map(listed)));
            if !keys.is_empty() {
                evidence.rooms.insert(rooms[0].property_id.clone(), keys);
            }
        }
    }
    Ok(evidence)
}

/// `None` for a map or a status that the matching does not know.
fn place_ref(place: &Place) -> Option<PlaceRef> {
    Some(PlaceRef {
        source: match place.source.as_str() {
            "google" => PlaceSource::Google,
            "overture" => PlaceSource::Overture,
            _ => return None,
        },
        place_id: place.place_id.clone(),
        rank: u32::try_from(place.rank).ok()?,
        status: match place.status.as_str() {
            "confident" => PlaceStatus::Confident,
            "ambiguous" => PlaceStatus::Ambiguous,
            "ranked" => PlaceStatus::Ranked,
            _ => return None,
        },
    })
}

fn listed(room: &NamedRoom) -> ListedRoom {
    ListedRoom {
        name: room.name.clone(),
        max_occupancy: u32::try_from(room.adults).unwrap_or_default(),
        area_sq_m: room.area_sq_m,
    }
}
