//! What a destination field suggests while somebody types.

use abeds_db::suggestions;
use abeds_foundation::error::ApiError;

use crate::failed;
use crate::types::Suggestion;

/// The suggestions fill a field that opens while somebody types, so there are few of them.
const DEFAULT_SUGGESTIONS: i64 = 10;
const MAX_SUGGESTIONS: i64 = 25;
/// How many regions, and how many cities, come before the hotels at most.
const MAX_PLACES: usize = 5;

/// What somebody may mean who has typed `text` so far: regions, then cities, then hotels, together never
/// more than `limit`. Nothing for a single letter.
pub async fn suggest(text: &str, limit: i64) -> Result<Vec<Suggestion>, ApiError> {
    let text = text.trim();
    let limit = if limit <= 0 {
        DEFAULT_SUGGESTIONS
    } else {
        limit.min(MAX_SUGGESTIONS)
    } as usize;
    let mut items = Vec::with_capacity(limit);
    if text.chars().count() < 2 {
        return Ok(items);
    }
    let lost = |error| failed("autocomplete failed", &error);

    // The cities and the hotels are worth showing without the regions.
    let regions = suggestions::regions(text, limit.min(MAX_PLACES) as u64).await;
    let regions = regions.unwrap_or_else(|error| {
        tracing::warn!(%error, "no regions could be suggested");
        Vec::new()
    });
    items.extend(regions.into_iter().map(of_region));
    if items.len() < limit {
        let cities = suggestions::cities(text, (limit - items.len()).min(MAX_PLACES) as u64).await;
        items.extend(cities.map_err(lost)?.into_iter().map(of_city));
    }
    if items.len() < limit {
        let hotels = suggestions::hotels(text, (limit - items.len()) as u64).await;
        items.extend(hotels.map_err(lost)?.into_iter().map(of_hotel));
    }
    Ok(items)
}

fn of_region(region: suggestions::Region) -> Suggestion {
    let kind = region.kind.trim();
    let sublabel = if region.country_code.is_empty() {
        kind.to_owned()
    } else {
        format!("{kind} · {}", region.country_code).trim().to_owned()
    };
    Suggestion {
        r#type: "region".to_owned(),
        id: region.region_id,
        label: region.name_full,
        sublabel,
        country_code: region.country_code,
        latitude: region.latitude,
        longitude: region.longitude,
        property_count: region.property_count,
    }
}

fn of_city(city: suggestions::City) -> Suggestion {
    Suggestion {
        r#type: "city".to_owned(),
        label: if city.country_code.is_empty() {
            city.city.clone()
        } else {
            format!("{}, {}", city.city, city.country_code)
        },
        id: city.city,
        sublabel: format!("City · {} properties", city.property_count),
        country_code: city.country_code,
        latitude: city.latitude,
        longitude: city.longitude,
        property_count: city.property_count,
    }
}

fn of_hotel(hotel: suggestions::Hotel) -> Suggestion {
    let place = if hotel.country_code.is_empty() {
        hotel.city
    } else {
        format!("{}, {}", hotel.city, hotel.country_code).trim().to_owned()
    };
    Suggestion {
        r#type: "property".to_owned(),
        id: hotel.property_id,
        label: hotel.name,
        sublabel: match hotel.star {
            Some(star) if star > 0.0 => format!("{star:.1}★ · {place}"),
            _ => place,
        },
        country_code: hotel.country_code,
        latitude: hotel.latitude,
        longitude: hotel.longitude,
        property_count: 1,
    }
}
