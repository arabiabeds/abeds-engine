//! `abeds.v1.WebhookService`: the journal of what suppliers told us. The subscription is REST only.

use std::collections::BTreeMap;
use std::sync::Arc;

use abeds_auth::{Clients, Module, Principal};
use abeds_db::notifications::{Filter, Notification};
use abeds_foundation::json::rfc3339;
use tonic::codec::CompressionEncoding::Gzip;
use tonic::service::interceptor::InterceptedService;
use tonic::{Request, Response, Status, async_trait};

use super::{Gate, MAX_MESSAGE, unrecorded};
use crate::pb;
use crate::pb::webhook_service_server::{WebhookService, WebhookServiceServer};
use crate::webhooks::{Listing, journal};

pub struct Service;

pub fn service(clients: &Arc<Clients>) -> InterceptedService<WebhookServiceServer<Service>, Gate> {
    let service = WebhookServiceServer::new(Service)
        .max_decoding_message_size(MAX_MESSAGE)
        .max_encoding_message_size(MAX_MESSAGE)
        .accept_compressed(Gzip)
        .send_compressed(Gzip);
    InterceptedService::new(service, Gate::new(clients, Some(Module::Webhooks)))
}

#[async_trait]
impl WebhookService for Service {
    async fn list_notifications(
        &self,
        request: Request<pb::ListNotificationsRequest>,
    ) -> Result<Response<pb::ListNotificationsResponse>, Status> {
        let list = async |wanted: pb::ListNotificationsRequest, caller: &Principal| {
            let listing = Listing {
                filter: Filter {
                    client_id: None,
                    event_type: &wanted.event_type,
                    itinerary_id: &wanted.itinerary_id,
                    endpoint: &wanted.endpoint,
                    status: &wanted.status,
                },
                limit: wanted.limit.into(),
                offset: wanted.offset.into(),
            };
            let page = journal(listing, caller).await?;
            Ok(pb::ListNotificationsResponse {
                total: page.total as i32,
                returned: page.notifications.len() as i32,
                limit: page.limit as i32,
                offset: page.offset as i32,
                notifications: page.notifications.into_iter().map(Into::into).collect(),
            })
        };
        unrecorded("abeds.v1.WebhookService/ListNotifications", request, list).await
    }
}

impl From<Notification> for pb::Notification {
    fn from(notification: Notification) -> Self {
        Self {
            headers: headers(notification.headers.as_deref().unwrap_or_default()),
            notification_id: notification.notification_id,
            itinerary_id: notification.itinerary_id,
            event_type: notification.event_type,
            endpoint: notification.endpoint,
            status: notification.status,
            property_hcn: notification.hotel_confirmation_number,
            created_at: rfc3339(notification.created_at),
            raw_payload: notification.payload,
        }
    }
}

/// A header can come more than once. A message has one text for each.
fn headers(document: &str) -> BTreeMap<String, String> {
    let headers: BTreeMap<String, Vec<String>> = serde_json::from_str(document).unwrap_or_default();
    headers
        .into_iter()
        .map(|(name, values)| (name, values.join(", ")))
        .collect()
}
