//! Webhooks in the words of v1: what suppliers told us, and what we tell the client's own server.

use std::sync::Arc;

use abeds_auth::Principal;
use abeds_booking::Received;
use abeds_content::failed;
use abeds_db::notifications::{self, Filter, Notification};
use abeds_db::webhooks::Delivery;
use abeds_foundation::error::ApiError;
use abeds_foundation::json::rfc3339;
use abeds_search::paging;
use abeds_webhooks::{Deliveries, Subscribed, Webhooks};
use serde_json::value::RawValue;

use crate::booking::{buyer, milliseconds};
use crate::v1;

/// What the endpoints of a client's subscription work with.
pub type Hooks = Arc<Webhooks>;

/// The journal as it was asked for. Whose bookings it is about is not for the caller to say, so a `client_id`
/// in the filter does not count.
pub(crate) struct Listing<'a> {
    pub filter: Filter<'a>,
    pub limit: i64,
    pub offset: i64,
}

pub(crate) struct Page {
    pub total: i64,
    pub limit: i64,
    pub offset: i64,
    pub notifications: Vec<Notification>,
}

pub(crate) async fn journal(listing: Listing<'_>, caller: &Principal) -> Result<Page, ApiError> {
    let limit = paging::limit(listing.limit);
    let offset = paging::offset(listing.offset, "")?;
    let client_id = buyer(caller, None).client_id;
    let filter = Filter {
        client_id: client_id.as_deref(),
        ..listing.filter
    };
    let failed = |error| failed("notification list failed", &error);
    let total = notifications::count(&filter).await.map_err(failed)?;
    let page = notifications::page(&filter, offset as u64, limit as u64);
    Ok(Page {
        total: total as i64,
        limit,
        offset,
        notifications: page.await.map_err(failed)?,
    })
}

/// Whose subscription it is. The portal signs in without a key, so it has none.
pub(crate) fn owner(caller: &Principal) -> Result<String, ApiError> {
    buyer(caller, None).client_id.ok_or_else(|| {
        ApiError::forbidden(
            "a webhook subscription belongs to a partner API key; sign the request with the key whose events you \
             want pushed",
        )
    })
}

impl From<Page> for v1::webhook::NotificationList {
    fn from(page: Page) -> Self {
        Self {
            total: page.total,
            returned: page.notifications.len() as i64,
            limit: page.limit,
            offset: page.offset,
            notifications: page.notifications.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<Notification> for v1::webhook::Notification {
    fn from(notification: Notification) -> Self {
        Self {
            notification_id: notification.notification_id,
            itinerary_id: notification.itinerary_id,
            event_type: notification.event_type,
            endpoint: notification.endpoint,
            status: notification.status,
            property_hcn: notification.hotel_confirmation_number,
            raw_payload: document(notification.payload),
            headers: notification.headers.and_then(document),
            created_at: rfc3339(notification.created_at),
        }
    }
}

impl From<Received> for v1::webhook::NotificationSimulated {
    fn from(received: Received) -> Self {
        let effect = received.effect.as_str();
        Self {
            success: true,
            notification_id: received.notification.notification_id,
            itinerary_id: received.notification.itinerary_id,
            event_type: received.notification.event_type,
            endpoint: received.notification.endpoint,
            supplier_code: received.supplier_code,
            property_hcn: received.notification.hotel_confirmation_number,
            effects: vec![effect.to_owned()],
            execution_time_ms: milliseconds(received.took),
            message: format!("Notification recorded; effects applied: {effect}"),
            retail_settlement: String::new(),
        }
    }
}

impl From<Subscribed> for v1::webhook::Subscription {
    fn from(subscribed: Subscribed) -> Self {
        let Subscribed { subscription, secret } = subscribed;
        Self {
            url: subscription.url,
            all_events: subscription.events.is_empty(),
            events: subscription.events,
            test_mode: subscription.is_test,
            secret: secret.unwrap_or_default(),
            secret_rotated_at: rfc3339(subscription.secret_rotated_at),
            created_at: rfc3339(subscription.created_at),
            updated_at: rfc3339(subscription.updated_at),
        }
    }
}

impl From<Deliveries> for v1::webhook::DeliveryList {
    fn from(deliveries: Deliveries) -> Self {
        Self {
            total: deliveries.total as i64,
            deliveries: deliveries.deliveries.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<Delivery> for v1::webhook::Delivery {
    fn from(delivery: Delivery) -> Self {
        let next_attempt_at = match &*delivery.status {
            "pending" => rfc3339(delivery.next_attempt_at),
            _ => String::new(),
        };
        Self {
            delivery_id: delivery.id,
            event_id: delivery.event_id,
            event_type: delivery.event_type,
            itinerary_id: delivery.itinerary_id,
            booking_id: delivery.booking_id,
            status: delivery.status,
            attempts: delivery.attempts.into(),
            next_attempt_at,
            last_attempt_at: delivery.last_attempt_at.map(rfc3339).unwrap_or_default(),
            last_status_code: delivery.last_status_code.map(Into::into),
            last_error: delivery.last_error,
            delivered_at: delivery.delivered_at.map(rfc3339).unwrap_or_default(),
            redelivery_of: delivery.redelivery_of,
            created_at: rfc3339(delivery.created_at),
            payload: document(delivery.payload),
        }
    }
}

/// A document of the database, which holds no text that is not JSON.
fn document(text: String) -> Option<Box<RawValue>> {
    RawValue::from_string(text).ok()
}
