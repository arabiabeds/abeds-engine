//! Hotel content for REST and gRPC: the list of properties here, one property from `abeds-content`.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use abeds_auth::Principal;
use abeds_content::{failed, summary};
use abeds_db::properties::{self, Filter, Start};
use abeds_db::{AmenityDictionary, stats};
use abeds_foundation::error::ApiError;
use abeds_search::paging;

use crate::search::PartnerImages;
use crate::v1::content::{Property, PropertyList, RoomList};
use crate::v1::meta::Stats;

/// How long the number of all properties is used again. Counting them reads the largest table we have,
/// a client that pages through the catalogue asks for it with every page, and it changes only when an
/// import runs.
const TOTAL_LIFETIME: Duration = Duration::from_secs(5 * 60);

/// Which part of a list a caller wants, in the caller's own numbers.
#[derive(Clone, Copy, Debug, Default)]
pub struct Paging<'a> {
    pub limit: i64,
    pub offset: i64,
    /// The last entry of the page before. It counts instead of the offset.
    pub cursor: &'a str,
}

/// Reads hotel content. One per process, for the sake of what it remembers.
pub struct Contents {
    amenities: Arc<AmenityDictionary>,
    images: PartnerImages,
    total: Mutex<Option<(Instant, u64)>>,
}

impl Contents {
    pub fn new(amenities: Arc<AmenityDictionary>, images: PartnerImages) -> Self {
        Self {
            amenities,
            images,
            total: Mutex::default(),
        }
    }

    pub async fn properties(
        &self,
        filter: &Filter<'_>,
        paging: Paging<'_>,
        caller: &Principal,
    ) -> Result<PropertyList, ApiError> {
        let links = self.images.of(caller);
        let limit = paging::limit(paging.limit);
        let cursor = paging.cursor.trim();
        let (offset, start) = if cursor.is_empty() {
            let offset = paging::offset(paging.offset, "use the cursor parameter to page further")?;
            (offset, Start::Offset(offset as u64))
        } else {
            (paging.offset.max(0), Start::After(cursor))
        };
        let lost = |error| failed("property list failed", &error);
        let total = self.total(filter).await.map_err(lost)?;
        let page = properties::page(filter, start, limit as u64).await.map_err(lost)?;

        let last = page.last().filter(|_| page.len() as i64 == limit);
        Ok(PropertyList {
            total: total as i64,
            returned: page.len() as i64,
            limit,
            offset,
            next_cursor: last.map(|last| last.summary.property_id.clone()).unwrap_or_default(),
            properties: page
                .into_iter()
                .map(|listed| summary(listed.summary, listed.image, links.as_deref()))
                .collect(),
        })
    }

    async fn total(&self, filter: &Filter<'_>) -> abeds_db::Result<u64> {
        if !filter.is_empty() {
            return properties::count(filter).await;
        }
        let remembered = *self.total.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((counted, total)) = remembered
            && counted.elapsed() < TOTAL_LIFETIME
        {
            return Ok(total);
        }
        let total = properties::count(filter).await?;
        *self.total.lock().unwrap_or_else(PoisonError::into_inner) = Some((Instant::now(), total));
        Ok(total)
    }

    pub async fn property(&self, id: &str, caller: &Principal) -> Result<Property, ApiError> {
        let started = Instant::now();
        let links = self.images.of(caller);
        let mut property = abeds_content::property(id, &self.amenities, links.as_deref()).await?;
        property.execution_time_ms = started.elapsed().as_millis() as i64;
        Ok(property)
    }

    pub async fn rooms(&self, id: &str, caller: &Principal) -> Result<RoomList, ApiError> {
        let links = self.images.of(caller);
        let (property_id, rooms) = abeds_content::rooms(id, &self.amenities, links.as_deref()).await?;
        Ok(RoomList {
            property_id,
            total: rooms.len() as i64,
            rooms,
        })
    }
}

/// Counts the catalogue and the bookings of `client_id`, or of everybody for our own staff.
pub(crate) async fn count(client_id: Option<&str>) -> Result<Stats, ApiError> {
    let counts = stats::counts(client_id).await;
    let counts = counts.map_err(|error| failed("stats query failed", &error))?;
    Ok(Stats {
        total_properties: counts.properties,
        total_rooms: counts.rooms,
        total_room_tags: counts.room_tags,
        total_regions: counts.regions,
        total_hotel_mappings: 0,
        total_bookings: counts.bookings,
    })
}
