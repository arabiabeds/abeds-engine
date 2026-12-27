//! Regions and suggestions for REST and gRPC.

use std::collections::HashMap;

use abeds_content::failed;
use abeds_db::regions::{self, Filter};
use abeds_foundation::error::ApiError;
use abeds_search::paging;
use serde_json::value::RawValue;

use crate::v1::geography::{Region, RegionList};

/// The most properties a region lists.
const MAX_PROPERTY_IDS: u64 = 5000;

pub(crate) async fn regions(filter: &Filter<'_>, limit: i64, offset: i64) -> Result<RegionList, ApiError> {
    let limit = paging::limit(limit);
    let offset = paging::offset(offset, "narrow the query with filters")?;
    let read = async {
        let total = regions::count(filter).await?;
        let page = regions::page(filter, offset as u64, limit as u64).await?;
        let region_ids: Vec<&str> = page.iter().map(|region| &*region.region_id).collect();
        let counts = regions::property_counts(&region_ids).await?;
        abeds_db::Result::Ok((total, page, counts))
    };
    let (total, page, counts) = read.await.map_err(|error| failed("region list failed", &error))?;
    Ok(RegionList {
        total: total as i64,
        returned: page.len() as i64,
        limit,
        offset,
        regions: page.into_iter().map(|found| region(found, &counts)).collect(),
    })
}

/// What a caller wants to know of a region besides the region itself.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Include {
    pub outline: bool,
    pub property_ids: bool,
    pub ancestors: bool,
}

impl Include {
    /// Reads the parts a caller names, in any case. An unknown one is passed over.
    pub fn of<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        let mut include = Self::default();
        for name in names {
            match &*name.trim().to_lowercase() {
                "polygon" => include.outline = true,
                "property_ids" => include.property_ids = true,
                "ancestors" => include.ancestors = true,
                _ => {}
            }
        }
        include
    }
}

pub(crate) async fn region_of(id: &str, include: Include) -> Result<Region, ApiError> {
    let lost = |error| failed("region lookup failed", &error);
    let Some(found) = regions::by_id(id).await.map_err(lost)? else {
        return Err(ApiError::not_found(format!("region {id} was not found")));
    };
    let counts = regions::property_counts(&[id]).await.map_err(lost)?;
    let mut region = region(found, &counts);
    if include.outline || include.ancestors {
        let documents = regions::documents(id).await.map_err(lost)?;
        let json = |text: Option<String>| text.and_then(|text| RawValue::from_string(text).ok());
        region.polygon = json(documents.outline.filter(|_| include.outline));
        region.ancestors = json(documents.ancestors.filter(|_| include.ancestors));
    }
    if include.property_ids {
        let property_ids = regions::property_ids(id, MAX_PROPERTY_IDS).await;
        region.property_ids = property_ids.map_err(lost)?;
    }
    Ok(region)
}

fn region(region: regions::Region, property_counts: &HashMap<String, i64>) -> Region {
    Region {
        property_count: property_counts.get(&region.region_id).copied().unwrap_or_default(),
        region_id: region.region_id,
        r#type: region.kind,
        name: region.name,
        name_full: region.name_full,
        country_code: region.country_code,
        country_subdivision_code: region.country_subdivision_code,
        iata_airport_code: region.iata_airport_code,
        center_latitude: region.latitude,
        center_longitude: region.longitude,
        polygon: None,
        property_ids: Vec::new(),
        ancestors: None,
    }
}
