//! `abeds.v1.ContentService`: the hotel content of REST in messages.
//!
//! protobuf has no `null`, so a position nobody knows is 0, and the policies are a map of texts: a list
//! goes out as its JSON.

use std::collections::BTreeMap;
use std::sync::Arc;

use abeds_auth::{Clients, Module, Principal};
use abeds_db::properties::Filter;
use abeds_foundation::error::ApiError;
use abeds_foundation::json::{self, Any};
use tonic::codec::CompressionEncoding::Gzip;
use tonic::service::interceptor::InterceptedService;
use tonic::{Request, Response, Status, async_trait};

use super::{Gate, MAX_MESSAGE, unrecorded};
use crate::content::{Contents, Paging, count};
use crate::pb;
use crate::pb::content_service_server::{ContentService, ContentServiceServer};
use crate::v1::content::{Amenity, Image, Property, PropertySummary, Room};

pub struct Service(Arc<Contents>);

pub fn service(
    contents: Arc<Contents>,
    clients: &Arc<Clients>,
) -> InterceptedService<ContentServiceServer<Service>, Gate> {
    let service = ContentServiceServer::new(Service(contents))
        .max_decoding_message_size(MAX_MESSAGE)
        .max_encoding_message_size(MAX_MESSAGE)
        .accept_compressed(Gzip)
        .send_compressed(Gzip);
    InterceptedService::new(service, Gate::new(clients, Some(Module::Content)))
}

#[async_trait]
impl ContentService for Service {
    async fn list_properties(
        &self,
        request: Request<pb::ListPropertiesRequest>,
    ) -> Result<Response<pb::ListPropertiesResponse>, Status> {
        let list = async |wanted: pb::ListPropertiesRequest, caller: &Principal| {
            let filter = Filter {
                property_ids: &wanted.ids,
                text: &wanted.q,
                city: &wanted.city,
                country_code: &wanted.country_code,
                star_min: wanted.star_min,
                star_max: wanted.star_max,
            };
            let paging = Paging {
                limit: wanted.limit.into(),
                offset: wanted.offset.into(),
                cursor: "",
            };
            let list = self.0.properties(&filter, paging, caller).await?;
            Ok(pb::ListPropertiesResponse {
                total: list.total as i32,
                returned: list.returned as i32,
                limit: list.limit as i32,
                offset: list.offset as i32,
                properties: list.properties.into_iter().map(Into::into).collect(),
            })
        };
        unrecorded("abeds.v1.ContentService/ListProperties", request, list).await
    }

    async fn get_property(
        &self,
        request: Request<pb::GetPropertyRequest>,
    ) -> Result<Response<pb::PropertyDetail>, Status> {
        let get = async |wanted: pb::GetPropertyRequest, caller: &Principal| {
            let property_id = named(&wanted.property_id)?;
            Ok(self.0.property(property_id, caller).await?.into())
        };
        unrecorded("abeds.v1.ContentService/GetProperty", request, get).await
    }

    async fn list_rooms(
        &self,
        request: Request<pb::ListRoomsRequest>,
    ) -> Result<Response<pb::ListRoomsResponse>, Status> {
        let list = async |wanted: pb::ListRoomsRequest, caller: &Principal| {
            let list = self.0.rooms(named(&wanted.property_id)?, caller).await?;
            Ok(pb::ListRoomsResponse {
                property_id: list.property_id,
                total: list.total as i32,
                returned: list.rooms.len() as i32,
                rooms: list.rooms.into_iter().map(Into::into).collect(),
            })
        };
        unrecorded("abeds.v1.ContentService/ListRooms", request, list).await
    }

    async fn get_stats(&self, request: Request<pb::GetStatsRequest>) -> Result<Response<pb::Stats>, Status> {
        let get = async |_, caller: &Principal| {
            let stats = count(Some(&caller.commerce_tenant())).await?;
            Ok(pb::Stats {
                total_properties: stats.total_properties,
                total_rooms: stats.total_rooms,
                total_room_tags: stats.total_room_tags,
                total_regions: stats.total_regions,
                total_hotel_mappings: stats.total_hotel_mappings,
                total_bookings: stats.total_bookings,
            })
        };
        unrecorded("abeds.v1.ContentService/GetStats", request, get).await
    }
}

fn named(property_id: &str) -> Result<&str, ApiError> {
    if property_id.is_empty() {
        return Err(ApiError::invalid("property_id is required").with_field("property_id"));
    }
    Ok(property_id)
}

impl From<PropertySummary> for pb::PropertySummary {
    fn from(property: PropertySummary) -> Self {
        Self {
            property_id: property.property_id,
            name: property.name,
            category_id: property.category_id,
            category_name: property.category_name,
            address: property.address,
            city: property.city,
            state_province: property.state_province,
            postal_code: property.postal_code,
            country_code: property.country_code,
            latitude: property.latitude.unwrap_or_default(),
            longitude: property.longitude.unwrap_or_default(),
            star_rating: property.star_rating,
            hero_image: property.hero_image,
            phone: property.phone,
            checkin_begin: property.checkin_begin,
            checkin_end: property.checkin_end,
            checkout_time: property.checkout_time,
            chain_name: property.chain_name,
            brand_name: property.brand_name,
        }
    }
}

impl From<Property> for pb::PropertyDetail {
    fn from(property: Property) -> Self {
        let summary = property.summary;
        Self {
            property_id: summary.property_id,
            name: summary.name,
            category_id: summary.category_id,
            category_name: summary.category_name,
            address: summary.address,
            city: summary.city,
            state_province: summary.state_province,
            postal_code: summary.postal_code,
            country_code: summary.country_code,
            latitude: summary.latitude.unwrap_or_default(),
            longitude: summary.longitude.unwrap_or_default(),
            star_rating: summary.star_rating,
            hero_image: summary.hero_image,
            phone: summary.phone,
            checkin_begin: summary.checkin_begin,
            checkin_end: summary.checkin_end,
            checkout_time: summary.checkout_time,
            chain_name: summary.chain_name,
            brand_name: summary.brand_name,
            images: property.images.into_iter().map(Into::into).collect(),
            amenities: property.amenities.into_iter().map(Into::into).collect(),
            themes: property.themes,
            property_tags: property.property_tags,
            rooms: property.rooms.into_iter().map(Into::into).collect(),
            checkin_instructions: property.checkin_instructions,
            policies: as_texts(property.policies),
            fees: as_texts(property.fees),
            spoken_languages: property.spoken_languages,
            catalog_hotel_id: property.catalog_hotel_id,
            execution_time_ms: property.execution_time_ms,
            checkin: Some(pb::CheckinTerms {
                begin_time: property.checkin.begin_time,
                end_time: property.checkin.end_time,
                min_age: property.checkin.min_age.unwrap_or_default() as i32,
                instructions: property.checkin.instructions,
                special_instructions: property.checkin.special_instructions,
            }),
            checkout: Some(pb::CheckoutTerms {
                time: property.checkout.time,
                instructions: property.checkout.instructions,
            }),
        }
    }
}

fn as_texts(document: BTreeMap<String, Any>) -> BTreeMap<String, String> {
    let text = |value| match value {
        Any::Null => String::new(),
        Any::Bool(value) => value.to_string(),
        Any::Number(value) => value.to_string(),
        Any::String(text) => text,
        value => String::from_utf8(json::to_vec(&value).unwrap_or_default()).unwrap_or_default(),
    };
    document.into_iter().map(|(name, value)| (name, text(value))).collect()
}

impl From<Room> for pb::RoomDetail {
    fn from(room: Room) -> Self {
        Self {
            room_id: room.room_id,
            name: room.name,
            overview: room.overview,
            bed_group: room.bed_group,
            bed_summary: room.bed_summary,
            max_occupancy: room.max_occupancy as i32,
            max_adults: room.max_adults as i32,
            max_children: room.max_children as i32,
            area_sq_m: room.area_sq_m.unwrap_or_default(),
            area_sq_ft: room.area_sq_ft.unwrap_or_default(),
            room_category: room.room_category,
            view_type: room.view_type,
            bathroom_type: room.bathroom_type,
            amenities: room.amenities.into_iter().map(Into::into).collect(),
            tags: room.tags,
            images: room.images.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<Amenity> for pb::Amenity {
    fn from(amenity: Amenity) -> Self {
        Self {
            code: amenity.code,
            name: amenity.name,
            icon: amenity.icon,
        }
    }
}

impl From<Image> for pb::Image {
    fn from(image: Image) -> Self {
        Self {
            url: image.url,
            caption: image.caption,
            hero: image.hero,
            category: image.category,
        }
    }
}
