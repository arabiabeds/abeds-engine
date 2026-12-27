//! One attempt to tell a client: signed, sent once, and what follows from the answer.
//!
//! ```text
//! X-Abeds-Event        booking.cancelled
//! X-Abeds-Delivery     the number of the delivery
//! X-Abeds-Timestamp    seconds since 1970
//! X-Abeds-Signature    sha256=hex(HMAC-SHA256(secret, timestamp + "." + body))
//! ```
//!
//! The time is signed too, so that a client can refuse a request that somebody recorded and sends again.

use std::error::Error as _;
use std::sync::Arc;
use std::time::Duration;

use abeds_db::webhooks::{Job, Outcome, PING};
use hmac::{Hmac, KeyInit, Mac};
use jiff::{SignedDuration, Timestamp};
use laravel::http::client::{Client, Error, reqwest};
use sha2::Sha256;
use url::Url;

use crate::address::{Network, Refusal};

const PATIENCE: Duration = Duration::from_secs(10);

/// The wait after each failed attempt. After the last one the delivery has failed, 19 hours after the first.
const WAITS: [SignedDuration; 6] = [
    SignedDuration::from_mins(1),
    SignedDuration::from_mins(5),
    SignedDuration::from_mins(15),
    SignedDuration::from_hours(1),
    SignedDuration::from_hours(6),
    SignedDuration::from_hours(12),
];
/// An event is not sent any more when it is older, whatever the waits say: the deliveries may have stood
/// still for a while.
const MAX_AGE: SignedDuration = SignedDuration::from_hours(24);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attempt {
    /// `None` when no answer came.
    pub status_code: Option<u16>,
    /// Empty when the client has taken it. The client reads this in its log.
    pub error: String,
}

impl Attempt {
    pub fn failed(error: impl Into<String>) -> Self {
        Self {
            status_code: None,
            error: error.into(),
        }
    }
}

pub struct Sender {
    http: Client,
    network: Network,
}

impl Sender {
    pub fn new(network: Network) -> Self {
        Self::with_patience(network, PATIENCE)
    }

    fn with_patience(network: Network, patience: Duration) -> Self {
        let names = Arc::new(network.clone());
        let http = Client::new()
            .user_agent("ArabiaBeds-Webhooks/1")
            .timeout(SignedDuration::try_from(patience).expect("it is a few seconds"))
            .configure_transport(move |transport| {
                transport
                    // A proxy would connect for us, and to anywhere.
                    .no_proxy()
                    // Somewhere the client never named. A redirect is no sign that it took the event, either.
                    .redirect(reqwest::redirect::Policy::none())
                    // An attempt is one request. The next one has its own time.
                    .retry(reqwest::retry::never())
                    .dns_resolver(names.clone())
            });
        Self { http, network }
    }

    /// The answer is judged by its status. Its body is not even read: it could be endless.
    pub async fn send(&self, job: &Job, secret: &[u8]) -> Attempt {
        let Ok(url) = Url::parse(&job.url) else {
            return Attempt::failed("the subscription URL is not usable");
        };
        if let Err(refusal) = self.network.check_literal(&url) {
            return Attempt::failed(refusal.to_string());
        }
        let timestamp = Timestamp::now().as_second();
        let request = self
            .http
            .post(&job.url)
            .header("x-abeds-event", &job.event_type)
            .header("x-abeds-delivery", job.id.to_string())
            .header("x-abeds-timestamp", timestamp.to_string())
            .header(
                "x-abeds-signature",
                signature(secret, timestamp, job.payload.as_bytes()),
            )
            .body(job.payload.clone(), "application/json");
        match request.stream().await {
            Ok(answer) if answer.status().is_success() => Attempt {
                status_code: Some(answer.status().as_u16()),
                error: String::new(),
            },
            Ok(answer) => Attempt {
                status_code: Some(answer.status().as_u16()),
                error: format!("HTTP {}", answer.status().as_u16()),
            },
            Err(error) => Attempt::failed(reason(&error)),
        }
    }
}

fn signature(secret: &[u8], timestamp: i64, body: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).expect("a key of any length will do");
    mac.update(timestamp.to_string().as_bytes());
    mac.update(b".");
    mac.update(body);
    format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
}

/// Why no answer came. The error of the client library names every step on the way, the last one is why.
fn reason(error: &Error) -> String {
    if let Error::Connection(connection) = error
        && connection.is_timeout()
    {
        return format!("no response within {}s", PATIENCE.as_secs());
    }
    let mut cause = error.source();
    while let Some(next) = cause.and_then(|cause| cause.source()) {
        cause = Some(next);
    }
    match cause {
        Some(cause) if cause.is::<Refusal>() => cause.to_string(),
        Some(cause) => format!("connection failed: {cause}"),
        None => format!("connection failed: {error}"),
    }
}

/// What follows from an attempt. A ping is sent once: the client who asked for it is looking at the result.
pub fn outcome(job: &Job, attempt: Attempt, now: Timestamp) -> Outcome {
    let wait = usize::try_from(job.attempts - 1).ok().and_then(|made| WAITS.get(made));
    let next = wait.filter(|&&wait| job.event_type != PING && now.duration_since(job.created_at) + wait <= MAX_AGE);
    let (status, next_attempt_at) = match next {
        _ if attempt.error.is_empty() => ("delivered", now),
        Some(&wait) => ("pending", now + wait),
        None => ("failed", now),
    };
    Outcome {
        status,
        next_attempt_at,
        status_code: attempt.status_code,
        error: attempt.error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(event_type: &str, attempts: i32) -> Job {
        Job {
            id: 1,
            event_id: "evt_1".to_owned(),
            event_type: event_type.to_owned(),
            url: String::new(),
            secret_ciphertext: Vec::new(),
            secret_nonce: Vec::new(),
            payload: String::new(),
            attempts,
            created_at: Timestamp::UNIX_EPOCH,
        }
    }

    /// The status and the minutes until the next attempt, for a failure so many hours after the event.
    fn after(job: &Job, hours: i64) -> (&'static str, i64) {
        let now = job.created_at + SignedDuration::from_hours(hours);
        let outcome = outcome(job, Attempt::failed("no"), now);
        (outcome.status, outcome.next_attempt_at.duration_since(now).as_mins())
    }

    #[test]
    fn the_waits_grow_until_there_are_no_more() {
        let waits: Vec<_> = (1..=7)
            .map(|attempts| after(&job("booking.created", attempts), 0))
            .collect();
        let expected = [
            ("pending", 1),
            ("pending", 5),
            ("pending", 15),
            ("pending", 60),
            ("pending", 360),
            ("pending", 720),
            ("failed", 0),
        ];
        assert_eq!(waits, expected);
    }

    #[test]
    fn an_old_event_is_given_up() {
        assert_eq!(after(&job("booking.created", 6), 12), ("pending", 720));
        assert_eq!(after(&job("booking.created", 6), 13), ("failed", 0));
        assert_eq!(after(&job("booking.created", 1), 24), ("failed", 0));
    }

    #[test]
    fn a_ping_has_one_attempt() {
        assert_eq!(after(&job("ping", 1), 0), ("failed", 0));
    }

    /// Computed with `openssl dgst -sha256 -hmac`.
    #[test]
    fn the_signature_covers_the_time_and_the_body() {
        let signature = signature(b"whsec_test", 1_767_225_600, br#"{"event_id":"evt_1"}"#);
        assert_eq!(
            signature,
            "sha256=c73cd9f3791d28dcd9d6096603c2e04fc6acb24dfdac67c0c66c9a62b35f11d4"
        );
    }
}
