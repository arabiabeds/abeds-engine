//! Tells clients on their own servers what happens to their bookings, so that they need not ask.
//!
//! - An event is queued by the change it is about, in the same transaction: `abeds_db::partner_events`.
//! - [`Webhooks`] is what a client does with its subscription: change it, end it, test it, look at what was
//!   sent, and have something sent again. It only ever touches the rows of the client it is called for.
//! - [`Webhooks::send_due`] sends what is queued. An event can arrive twice, never not at all: a process that
//!   dies while it sends leaves the delivery to the next one.
//! - `address` decides where a client may send us, `delivery` signs, sends and plans the next attempt.

mod address;
mod delivery;

use std::time::Duration;

use abeds_db::webhooks::{self, Delivery, Filter, Job, PING, SealedSecret, Subscription};
use abeds_foundation::error::{ApiError, Code};
use abeds_foundation::seal::Sealer;
use futures_util::StreamExt;
use futures_util::stream;
use jiff::Timestamp;

pub use self::address::{Network, is_public};
use self::delivery::{Attempt, Sender, outcome};

/// What a subscription can ask for, in the order of the documentation. Clients are told to ignore a kind
/// they do not know, so more can be added.
pub const EVENTS: [&str; 7] = [
    "booking.created",
    "booking.confirmed",
    "booking.hcn_updated",
    "booking.cancelled",
    "booking.updated",
    "booking.change_request.updated",
    "booking.rooms_cancelled",
];

const PING_MESSAGE: &str = "This is a test delivery from the ArabiaBeds Partner API.";

/// How long a delivery belongs to the process that took it. That is far longer than an attempt can take, so
/// it is taken again only when that process is gone.
const LEASE: Duration = Duration::from_secs(120);
const BATCH: i64 = 20;
const AT_ONCE: usize = 4;

pub struct Webhooks {
    sealer: Sealer,
    network: Network,
    sender: Sender,
}

/// A subscription, with its secret when that was just made. It is shown only then.
#[derive(Clone, Debug)]
pub struct Subscribed {
    pub subscription: Subscription,
    pub secret: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Deliveries {
    pub total: u64,
    pub deliveries: Vec<Delivery>,
}

impl Webhooks {
    #[must_use]
    pub fn new(sealer: Sealer, network: Network) -> Self {
        Self {
            sealer,
            sender: Sender::new(network.clone()),
            network,
        }
    }

    /// Subscribes the client, or changes the address and the events of its subscription, which keeps its
    /// secret.
    pub async fn subscribe(
        &self,
        client_id: &str,
        is_test: bool,
        url: &str,
        events: &[String],
    ) -> Result<Subscribed, ApiError> {
        let url = url.trim();
        let checked = self.network.check(url).await;
        checked.map_err(|refusal| ApiError::invalid(refusal.to_string()).with_field("url"))?;
        let events = known(events)?;
        let (secret, sealed) = self.new_secret();
        let is_new = webhooks::subscribe(client_id, url, &events, is_test, sealed.as_parts()).await;
        let is_new = is_new.map_err(|error| failed("subscription", &error))?;
        Ok(Subscribed {
            subscription: self.subscription(client_id).await?,
            secret: is_new.then_some(secret),
        })
    }

    pub async fn subscription(&self, client_id: &str) -> Result<Subscription, ApiError> {
        let subscription = webhooks::subscription(client_id).await;
        let subscription = subscription.map_err(|error| failed("subscription read", &error))?;
        subscription.ok_or_else(no_subscription)
    }

    /// The old secret is worth nothing from now on, also for what is queued already.
    pub async fn change_secret(&self, client_id: &str) -> Result<Subscribed, ApiError> {
        let (secret, sealed) = self.new_secret();
        let is_changed = webhooks::change_secret(client_id, sealed.as_parts()).await;
        if !is_changed.map_err(|error| failed("secret rotation", &error))? {
            return Err(no_subscription());
        }
        Ok(Subscribed {
            subscription: self.subscription(client_id).await?,
            secret: Some(secret),
        })
    }

    pub async fn unsubscribe(&self, client_id: &str) -> Result<(), ApiError> {
        let was_there = webhooks::unsubscribe(client_id).await;
        match was_there.map_err(|error| failed("subscription delete", &error))? {
            true => Ok(()),
            false => Err(no_subscription()),
        }
    }

    /// Sends a ping while the client waits, and gives what came of it.
    pub async fn test(&self, client_id: &str) -> Result<Delivery, ApiError> {
        let failed = |error| failed("test delivery", &error);
        let ping = webhooks::ping(client_id, PING_MESSAGE, LEASE).await.map_err(failed)?;
        let ping = ping.ok_or_else(no_subscription)?;
        self.attempt(&ping).await.map_err(failed)?;
        let delivery = webhooks::delivery(Some(client_id), ping.id).await.map_err(failed)?;
        delivery.ok_or_else(no_delivery)
    }

    pub async fn deliveries(&self, filter: &Filter<'_>, offset: i64, limit: i64) -> Result<Deliveries, ApiError> {
        if !["", "pending", "delivered", "failed"].contains(&filter.status) {
            return Err(ApiError::invalid("status must be pending, delivered or failed").with_field("status"));
        }
        let limit = match u64::try_from(limit) {
            Ok(0) => 50,
            Ok(limit @ ..=250) => limit,
            _ => return Err(ApiError::invalid("limit must be between 1 and 250").with_field("limit")),
        };
        let offset = u64::try_from(offset);
        let offset = offset.map_err(|_| ApiError::invalid("offset must not be negative").with_field("offset"))?;
        let failed = |error| failed("delivery log read", &error);
        Ok(Deliveries {
            total: webhooks::count(filter).await.map_err(failed)?,
            deliveries: webhooks::page(filter, offset, limit).await.map_err(failed)?,
        })
    }

    /// Queues the event of a delivery once more. A delivery of another client is answered like one that
    /// does not exist. An operator has no client and reaches all of them.
    pub async fn redeliver(&self, client_id: Option<&str>, id: i64) -> Result<Delivery, ApiError> {
        let failed = |error| failed("redelivery", &error);
        let queued = webhooks::redeliver(client_id, id).await.map_err(failed)?;
        let queued = queued.ok_or_else(no_delivery)?;
        let delivery = webhooks::delivery(client_id, queued).await.map_err(failed)?;
        delivery.ok_or_else(no_delivery)
    }

    /// Sends what is due, until nothing is.
    pub async fn send_due(&self) -> laravel::Result<()> {
        loop {
            let jobs = webhooks::claim_due(BATCH, LEASE).await?;
            let is_last = (jobs.len() as i64) < BATCH;
            let sending = stream::iter(jobs).for_each_concurrent(AT_ONCE, async |job| {
                if let Err(error) = self.attempt(&job).await {
                    tracing::error!(%error, delivery_id = job.id, "what became of a webhook was not recorded");
                }
            });
            sending.await;
            if is_last {
                return Ok(());
            }
        }
    }

    /// Sends a delivery that this process has taken, and records what came of it.
    async fn attempt(&self, job: &Job) -> laravel::Result<()> {
        let secret = self.sealer.open_parts(&job.secret_nonce, &job.secret_ciphertext);
        let attempt = match secret {
            Ok(secret) => self.sender.send(job, &secret).await,
            // Only this client is concerned. The others in the batch get theirs.
            Err(error) => {
                tracing::error!(%error, delivery_id = job.id, "the secret of a webhook cannot be opened");
                Attempt::failed("the signing secret cannot be read")
            }
        };
        let outcome = outcome(job, attempt, Timestamp::now());
        webhooks::record(job.id, &outcome).await?;

        let (status, error) = (outcome.status, &outcome.error);
        tracing::info!(
            delivery_id = job.id,
            event_type = job.event_type,
            attempt = job.attempts,
            status,
            error,
            "a webhook was sent"
        );
        if status == "failed" && job.event_type != PING {
            tracing::error!(
                delivery_id = job.id,
                event_id = job.event_id,
                error,
                "a client was not told about an event after every attempt; send it again once its server works"
            );
        }
        Ok(())
    }

    fn new_secret(&self) -> (String, Sealed) {
        let mut random = [0; 32];
        getrandom::fill(&mut random).expect("the system has random numbers");
        let secret = format!("whsec_{}", hex::encode(random));
        let (nonce, ciphertext) = self.sealer.seal_parts(secret.as_bytes());
        (secret, Sealed { nonce, ciphertext })
    }
}

struct Sealed {
    nonce: Vec<u8>,
    ciphertext: Vec<u8>,
}

impl Sealed {
    fn as_parts(&self) -> SealedSecret<'_> {
        SealedSecret {
            nonce: &self.nonce,
            ciphertext: &self.ciphertext,
        }
    }
}

/// The events a client asks for, each once. None means all of them.
fn known(events: &[String]) -> Result<Vec<String>, ApiError> {
    let mut known: Vec<String> = Vec::new();
    for event in events
        .iter()
        .map(|event| event.trim())
        .filter(|event| !event.is_empty())
    {
        if !EVENTS.contains(&event) {
            let message = format!("unknown event type {event}; one of {}", EVENTS.join(", "));
            return Err(ApiError::invalid(message)
                .with_field("events")
                .with_detail("allowed", &EVENTS));
        }
        if !known.iter().any(|known| known == event) {
            known.push(event.to_owned());
        }
    }
    Ok(known)
}

fn no_subscription() -> ApiError {
    ApiError::not_found("this key has no webhook subscription")
}

fn no_delivery() -> ApiError {
    ApiError::not_found("delivery was not found, or this key no longer has a webhook subscription")
}

fn failed(step: &str, error: &laravel::Error) -> ApiError {
    tracing::error!(%error, "the webhook {step} failed");
    let message = format!("the webhook {step} failed; check the server logs for details");
    ApiError::new(Code::Internal, message)
}
