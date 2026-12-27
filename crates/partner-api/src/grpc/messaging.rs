//! `abeds.v1.MessagingService`: the conversation about a booking as calls.

use std::sync::Arc;

use abeds_auth::{Clients, Module, Principal};
use abeds_booking::NewMessage;
use abeds_foundation::json;
use abeds_sessionlog::Kind;
use tonic::codec::CompressionEncoding::Gzip;
use tonic::service::interceptor::InterceptedService;
use tonic::{Request, Response, Status, async_trait};

use super::booking::named;
use super::{Call, Calls, Gate, MAX_MESSAGE, Reply, status, unrecorded};
use crate::booking::{Bookings, buyer};
use crate::messaging::conversation;
use crate::pb;
use crate::pb::messaging_service_server::{MessagingService, MessagingServiceServer};
use crate::session::Sessions;
use crate::v1;

pub struct Service {
    bookings: Bookings,
    calls: Calls,
}

pub fn service(
    bookings: Bookings,
    clients: &Arc<Clients>,
    sessions: &Sessions,
) -> InterceptedService<MessagingServiceServer<Service>, Gate> {
    let calls = Calls(sessions.clone());
    let service = MessagingServiceServer::new(Service { bookings, calls })
        .max_decoding_message_size(MAX_MESSAGE)
        .max_encoding_message_size(MAX_MESSAGE)
        .accept_compressed(Gzip)
        .send_compressed(Gzip);
    InterceptedService::new(service, Gate::new(clients, Some(Module::Messaging)))
}

#[async_trait]
impl MessagingService for Service {
    async fn list_messages(
        &self,
        request: Request<pb::ListMessagesRequest>,
    ) -> Result<Response<pb::ListMessagesResponse>, Status> {
        let list = async |wanted: pb::ListMessagesRequest, caller: &Principal| {
            let itinerary_id = named(&wanted.itinerary_id)?;
            let messages = self.bookings.messages(&buyer(caller, None), itinerary_id).await?;
            let list = conversation(messages, wanted.itinerary_id);
            // REST has no pages here. The total counts the whole conversation.
            let limit = match wanted.limit {
                limit if limit > 0 => limit as usize,
                _ => usize::MAX,
            };
            let page = list
                .messages
                .into_iter()
                .skip(wanted.offset.max(0) as usize)
                .take(limit);
            Ok(pb::ListMessagesResponse {
                itinerary_id: list.itinerary_id,
                total_messages: list.total_messages as i32,
                messages: page.map(Into::into).collect(),
            })
        };
        unrecorded("abeds.v1.MessagingService/ListMessages", request, list).await
    }

    async fn send_message(
        &self,
        request: Request<pb::SendMessageRequest>,
    ) -> Result<Response<pb::SendMessageResponse>, Status> {
        let itinerary_id = named(&request.get_ref().itinerary_id).map_err(status)?.to_owned();
        let send = async |call: Call<pb::SendMessageRequest>, _| {
            let buyer = buyer(&call.caller, call.recorder);
            let sent = self
                .bookings
                .send_message(&buyer, &itinerary_id, &call.message.into())
                .await?;
            let answer = pb::SendMessageResponse::from(v1::messaging::MessageSent::from(sent));
            let log = json::to_vec(&answer).unwrap_or_default();
            Ok(Reply::Whole { answer, log })
        };
        let name = "abeds.v1.MessagingService/SendMessage";
        let on = Some(&*itinerary_id);
        self.calls.run_on(name, Kind::Messaging, on, request, send).await
    }
}

impl From<pb::SendMessageRequest> for NewMessage {
    fn from(request: pb::SendMessageRequest) -> Self {
        Self {
            message_text: request.message_text,
            category: request.category,
            sender_type: request.sender_type,
            sender_name: request.sender_name,
        }
    }
}

impl From<v1::messaging::MessageSent> for pb::SendMessageResponse {
    fn from(sent: v1::messaging::MessageSent) -> Self {
        Self {
            success: sent.success,
            test_mode: sent.test_mode,
            message_id: sent.message_id,
            itinerary_id: sent.itinerary_id,
            message: sent.message.map(Into::into),
            auto_reply: sent.auto_reply.map(Into::into),
        }
    }
}

impl From<v1::messaging::Message> for pb::Message {
    fn from(message: v1::messaging::Message) -> Self {
        Self {
            message_id: message.message_id,
            itinerary_id: message.itinerary_id,
            sender_type: message.sender_type,
            sender_name: message.sender_name,
            message_text: message.message_text,
            category: message.category,
            created_at: message.created_at,
        }
    }
}
