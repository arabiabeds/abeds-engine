//! `abeds.v1.GeographyService`: the regions and suggestions of REST in messages.

use std::sync::Arc;

use abeds_auth::{Clients, Module};
use abeds_db::regions::Filter;
use abeds_foundation::decode::decode;
use abeds_foundation::error::ApiError;
use serde::Deserialize;
use serde_json::value::RawValue;
use tonic::codec::CompressionEncoding::Gzip;
use tonic::service::interceptor::InterceptedService;
use tonic::{Request, Response, Status, async_trait};

use super::{Gate, MAX_MESSAGE, unrecorded};
use crate::geography::{self, Include};
use crate::pb;
use crate::pb::geography_service_server::{GeographyService, GeographyServiceServer};
use crate::v1::geography::{Region, Suggestion};

pub struct Service;

pub fn service(clients: &Arc<Clients>) -> InterceptedService<GeographyServiceServer<Service>, Gate> {
    let service = GeographyServiceServer::new(Service)
        .max_decoding_message_size(MAX_MESSAGE)
        .max_encoding_message_size(MAX_MESSAGE)
        .accept_compressed(Gzip)
        .send_compressed(Gzip);
    InterceptedService::new(service, Gate::new(clients, Some(Module::Geography)))
}

#[async_trait]
impl GeographyService for Service {
    async fn list_regions(
        &self,
        request: Request<pb::ListRegionsRequest>,
    ) -> Result<Response<pb::ListRegionsResponse>, Status> {
        let list = async |wanted: pb::ListRegionsRequest, _: &_| {
            let kinds: Vec<String> = wanted.r#type.iter().map(|kind| kind.trim().to_lowercase()).collect();
            let filter = Filter {
                text: &wanted.q,
                kinds: &kinds,
                country_code: &wanted.country_code,
            };
            let list = geography::regions(&filter, wanted.limit.into(), wanted.offset.into()).await?;
            Ok(pb::ListRegionsResponse {
                total: list.total as i32,
                returned: list.returned as i32,
                limit: list.limit as i32,
                offset: list.offset as i32,
                regions: list.regions.into_iter().map(Into::into).collect(),
            })
        };
        unrecorded("abeds.v1.GeographyService/ListRegions", request, list).await
    }

    async fn get_region(&self, request: Request<pb::GetRegionRequest>) -> Result<Response<pb::RegionDetail>, Status> {
        let get = async |wanted: pb::GetRegionRequest, _: &_| {
            if wanted.region_id.is_empty() {
                return Err(ApiError::invalid("region_id is required").with_field("region_id"));
            }
            let include = Include::of(wanted.include.iter().map(String::as_str));
            Ok(geography::region_of(&wanted.region_id, include).await?.into())
        };
        unrecorded("abeds.v1.GeographyService/GetRegion", request, get).await
    }

    async fn autocomplete(
        &self,
        request: Request<pb::AutocompleteRequest>,
    ) -> Result<Response<pb::AutocompleteResponse>, Status> {
        let suggest = async |wanted: pb::AutocompleteRequest, _: &_| {
            let suggestions = abeds_content::suggest(&wanted.q, wanted.limit.into()).await?;
            Ok(pb::AutocompleteResponse {
                items: suggestions.into_iter().map(Into::into).collect(),
            })
        };
        unrecorded("abeds.v1.GeographyService/Autocomplete", request, suggest).await
    }
}

impl From<Region> for pb::Region {
    fn from(region: Region) -> Self {
        Self {
            region_id: region.region_id,
            r#type: region.r#type,
            name: region.name,
            name_full: region.name_full,
            country_code: region.country_code,
            country_subdivision_code: region.country_subdivision_code,
            iata_airport_code: region.iata_airport_code,
            center_latitude: region.center_latitude.unwrap_or_default(),
            center_longitude: region.center_longitude.unwrap_or_default(),
            property_count: region.property_count,
        }
    }
}

impl From<Region> for pb::RegionDetail {
    fn from(region: Region) -> Self {
        Self {
            polygon: region.polygon.map(|outline| outline.get().to_owned()),
            property_ids: region.property_ids,
            ancestors: region.ancestors.as_deref().map(ancestors).unwrap_or_default(),
            region_id: region.region_id,
            r#type: region.r#type,
            name: region.name,
            name_full: region.name_full,
            country_code: region.country_code,
            country_subdivision_code: region.country_subdivision_code,
            iata_airport_code: region.iata_airport_code,
            center_latitude: region.center_latitude.unwrap_or_default(),
            center_longitude: region.center_longitude.unwrap_or_default(),
            property_count: region.property_count,
        }
    }
}

/// The regions above one, out of the stored document. Expedia calls the id `id`, our contract
/// `region_id`; nearly always there is a type besides and nothing else.
fn ancestors(document: &RawValue) -> Vec<pb::Region> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Known {
        id: String,
    }

    // Read twice: a flattened struct would lose the lenient reading of its fields.
    let document = document.get().as_bytes();
    let (Ok(known), Ok(regions)) = (decode::<Vec<Known>>(document), decode::<Vec<Region>>(document)) else {
        return Vec::new();
    };
    let region = |(known, mut region): (Known, Region)| {
        if region.region_id.is_empty() {
            region.region_id = known.id;
        }
        region.into()
    };
    known.into_iter().zip(regions).map(region).collect()
}

impl From<Suggestion> for pb::AutocompleteItem {
    fn from(suggestion: Suggestion) -> Self {
        Self {
            r#type: suggestion.r#type,
            id: suggestion.id,
            label: suggestion.label,
            sublabel: suggestion.sublabel,
            country_code: suggestion.country_code,
            latitude: suggestion.latitude.unwrap_or_default(),
            longitude: suggestion.longitude.unwrap_or_default(),
            property_count: suggestion.property_count,
        }
    }
}
