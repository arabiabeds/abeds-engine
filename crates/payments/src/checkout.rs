//! Checkout.com, over its JSON API.
//!
//! The browser gets a token for the card from Checkout.com's own form. So [`open`](Gateway::open) asks nobody and only
//! makes up an id, and the money is held once the token is here. When the bank asks something, the browser goes to
//! `redirect_url` and comes back to one of our pages, and what came of it is read with [`find`](Gateway::find).
//!
//! A capture is only accepted at first (`202`). Whether the money was taken is known a moment or some hours later, from
//! the payment, from its actions or from a notice:
//!
//! ```text
//! the payment                    the capture
//! Captured                       taken
//! Voided, Expired, Declined      refused, and nothing is held any more
//! Authorized                     its action says approved or not. Without one it is pending
//! ```

use std::time::Duration;

use abeds_foundation::decode::decode;
use async_trait::async_trait;
use jiff::Timestamp;
use laravel::http::HeaderMap;
use laravel::http::client::{self, PendingRequest};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;
use tokio::time::{Instant, sleep_until, timeout_at};

use crate::{ByToken, Capture, Card, Change, Decline, Error, Gateway, NewHold, NotSigned, Notice, Result, Status};
use crate::{Token, header, is_recent, is_signed};

/// Begins the ids of payments that Checkout.com does not know yet.
const OURS: &str = "ckoref_";
const SIGNATURE: &str = "cko-signature";

/// How long the agent waits for the end of a capture, and when it is looked for. Most of them end at once.
const PATIENCE: Duration = Duration::from_secs(3);
const LOOKS: [Duration; 3] = [Duration::ZERO, Duration::from_millis(300), Duration::from_millis(1200)];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Environment {
    Sandbox,
    Production,
}

pub struct Checkout {
    pub secret_key: String,
    pub public_key: String,
    /// Which of our accounts there the money goes to.
    pub channel: String,
    pub webhook_secret: String,
    pub environment: Environment,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Payment {
    id: String,
    status: String,
    amount: i64,
    response_code: String,
    response_summary: String,
    risk: Risk,
    source: Source,
    #[serde(rename = "_links")]
    links: Links,
    balances: Balances,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Risk {
    flagged: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Source {
    scheme: String,
    last4: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Links {
    redirect: Link,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Link {
    href: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Balances {
    total_captured: i64,
}

/// What was done with a payment.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Action {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    amount: i64,
    /// Missing while nobody knows.
    approved: Option<bool>,
    response_code: String,
    response_summary: String,
}

/// The answer to something we asked to be done.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Accepted {
    action_id: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Mistake {
    error_type: String,
    error_codes: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Event {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    created_on: String,
    /// Some events name their time so.
    timestamp: String,
    data: Payment,
}

/// An answer, whatever its status.
struct Answer {
    status: u16,
    body: Vec<u8>,
}

impl Answer {
    /// A field we cannot read must not hide the rest.
    fn read<T: DeserializeOwned + Default>(&self) -> T {
        decode(&self.body).unwrap_or_else(|unreadable| unreadable.partial)
    }

    fn failed(&self, what: &str) -> Error {
        let Mistake {
            error_type,
            error_codes,
        } = self.read();
        let codes = error_codes.join(",");
        Error::Failed(format!("checkout: {what}: {} {error_type} {codes}", self.status))
    }

    fn successful<T: DeserializeOwned + Default>(&self, what: &str) -> Result<T> {
        if self.status < 300 {
            Ok(self.read())
        } else {
            Err(self.failed(what))
        }
    }
}

impl Checkout {
    fn url(&self, path: &str) -> String {
        let host = match self.environment {
            Environment::Sandbox => "https://api.sandbox.checkout.com",
            Environment::Production => "https://api.checkout.com",
        };
        format!("{host}{path}")
    }

    async fn send(&self, request: PendingRequest) -> Result<Answer> {
        let answer = request.token(&self.secret_key).accept_json().send().await;
        let answer = answer.map_err(|error| Error::Failed(format!("checkout: {error}")))?;
        Ok(Answer {
            status: answer.status().as_u16(),
            body: answer.bytes().to_vec(),
        })
    }

    async fn read<T: DeserializeOwned + Default>(&self, path: &str, id: &str) -> Result<T> {
        let request = client::get(self.url(path)).url_parameters([("id", id)]);
        self.send(request).await?.successful(path)
    }

    async fn payment(&self, id: &str) -> Result<Payment> {
        let payment: Payment = self.read("/payments/{id}", id).await?;
        if payment.id.is_empty() {
            return Err(Error::Failed(format!("checkout: payment {id} cannot be read")));
        }
        Ok(payment)
    }

    async fn act(&self, path: &str, id: &str, body: serde_json::Value, key: &str) -> Result<Accepted> {
        let request = client::post(self.url(path)).url_parameters([("id", id)]).json(body);
        let answer = self.send(request.header("cko-idempotency-key", key)).await?;
        answer.successful(path)
    }

    /// `action` is the capture whose refusal counts. Any does when it is empty.
    async fn outcome(&self, id: &str, action: &str) -> Result<Capture> {
        let payment = self.payment(id).await?;
        match payment.standing() {
            Status::Captured => return Ok(Capture::Taken(payment.captured())),
            Status::Held => {}
            standing if standing == Status::Canceled || payment.status.eq_ignore_ascii_case("declined") => {
                return Ok(Capture::Refused {
                    decline: Decline {
                        message: format!("the hold ended before it was captured ({})", payment.status),
                        code: payment.status,
                        is_flagged: false,
                    },
                    is_held: false,
                });
            }
            _ => return Ok(Capture::Pending),
        }
        let actions: Vec<Action> = self.read("/payments/{id}/actions", id).await?;
        Ok(decided(payment, &actions, action))
    }
}

/// What the actions of a payment that is still held say about its capture. An approved one counts more than a refused
/// one, because somebody may have captured it again by hand.
fn decided(payment: Payment, actions: &[Action], wanted: &str) -> Capture {
    let captures = || {
        let captures = actions
            .iter()
            .filter(|action| action.kind.eq_ignore_ascii_case("capture"));
        captures.filter_map(|action| Some((action, action.approved?)))
    };
    if let Some((taken, _)) = captures().find(|(_, is_approved)| *is_approved) {
        return Capture::Taken(Card {
            amount: taken.amount,
            ..payment.card()
        });
    }
    let refused = captures().find(|(action, _)| {
        let is_wanted = wanted.is_empty() || action.id == wanted;
        is_wanted && !action.response_code.is_empty()
    });
    refused.map_or(Capture::Pending, |(refused, _)| Capture::Refused {
        decline: declined(&refused.response_code, &refused.response_summary),
        is_held: true,
    })
}

fn declined(code: &str, summary: &str) -> Decline {
    let summary = match summary.trim() {
        "" => "the card was not accepted",
        summary => summary,
    };
    Decline {
        message: summary.to_owned(),
        code: code.to_owned(),
        is_flagged: false,
    }
}

impl Payment {
    fn standing(&self) -> Status {
        match self.status.trim().to_ascii_lowercase().as_str() {
            "authorized" => Status::Held,
            "captured" | "paid" | "partially captured" | "refunded" | "partially refunded" => Status::Captured,
            "voided" | "canceled" | "cancelled" | "expired" => Status::Canceled,
            "pending" => Status::RequiresAction,
            // Declined, or something new: nothing we could take is held.
            _ => Status::RequiresPaymentMethod,
        }
    }

    fn card(self) -> Card {
        let status = self.standing();
        let refusal = match status {
            Status::Held if self.risk.flagged => Some(Decline {
                message: "flagged by the risk checks".to_owned(),
                code: self.response_code,
                is_flagged: true,
            }),
            Status::RequiresPaymentMethod if !self.response_summary.is_empty() => {
                Some(declined(&self.response_code, &self.response_summary))
            }
            _ => None,
        };
        Card {
            id: self.id,
            client_secret: String::new(),
            status,
            amount: self.amount,
            brand: self.source.scheme.to_ascii_lowercase(),
            last4: self.source.last4,
            redirect_url: String::new(),
            refusal,
        }
    }

    fn captured(self) -> Card {
        let amount = match self.balances.total_captured {
            taken @ 1.. => taken,
            _ => self.amount,
        };
        Card { amount, ..self.card() }
    }
}

#[async_trait]
impl Gateway for Checkout {
    fn name(&self) -> &'static str {
        "checkout"
    }

    fn publishable_key(&self) -> &str {
        &self.public_key
    }

    fn by_token(&self) -> Option<&dyn ByToken> {
        Some(self)
    }

    async fn open(&self, hold: &NewHold<'_>) -> Result<Card> {
        Ok(Card {
            id: format!("{OURS}{}", hold.key),
            status: Status::RequiresPaymentMethod,
            amount: hold.amount,
            ..Card::default()
        })
    }

    async fn find(&self, id: &str) -> Result<Card> {
        if id.starts_with(OURS) {
            return Ok(Card {
                id: id.to_owned(),
                status: Status::RequiresPaymentMethod,
                ..Card::default()
            });
        }
        self.payment(id).await.map(Payment::card)
    }

    async fn capture(&self, id: &str, amount: i64, key: &str) -> Result<Capture> {
        let accepted = self
            .act("/payments/{id}/captures", id, json!({ "amount": amount }), key)
            .await;
        let begin = Instant::now();
        let (end, look) = (begin + PATIENCE, |action| self.outcome(id, action));
        let accepted = match accepted {
            Ok(accepted) => accepted,
            // Its answer may be all that was lost.
            Err(error) => {
                return match timeout_at(end, look("")).await {
                    Ok(Ok(taken @ Capture::Taken(_))) => Ok(taken),
                    _ => Err(error),
                };
            }
        };
        for after in LOOKS {
            sleep_until(begin + after).await;
            match timeout_at(end, look(&accepted.action_id)).await {
                Ok(Ok(Capture::Pending)) => {}
                Ok(Ok(capture)) => return Ok(capture),
                // It is accepted all the same.
                Ok(Err(_)) | Err(_) => {}
            }
        }
        Ok(Capture::Pending)
    }

    async fn captured(&self, id: &str) -> Result<Capture> {
        self.outcome(id, "").await
    }

    /// For days Checkout answers a key it knows with what it has done for it. The key of the caller names our payment,
    /// which can have had another card before, so this one is made of the id at Checkout.
    async fn release(&self, id: &str, _: &str) -> Result<()> {
        let key = format!("{id}-void");
        match self.find(id).await?.status {
            Status::Held => self.act("/payments/{id}/voids", id, json!({}), &key).await.map(drop),
            Status::Captured => Err(Error::Failed(format!(
                "checkout: payment {id} is captured and cannot be released"
            ))),
            // Declined, over already, or waiting for the bank. That one ends by itself.
            _ => Ok(()),
        }
    }

    async fn refund(&self, id: &str, amount: i64, key: &str) -> Result<()> {
        let body = json!({ "amount": amount });
        self.act("/payments/{id}/refunds", id, body, key).await.map(drop)
    }

    /// The signature is that of the body alone, so the time in the body says how old it is.
    fn notice(&self, headers: &HeaderMap, body: &[u8], now: Timestamp) -> Result<Notice, NotSigned> {
        if !is_signed(&self.webhook_secret, &[body], header(headers, SIGNATURE)) {
            return Err(NotSigned);
        }
        let event: Event = decode(body).map_err(|_| NotSigned)?;
        let time = match &*event.created_on {
            "" => &event.timestamp,
            time => time,
        };
        let is_recent = time.parse().is_ok_and(|at| is_recent(at, now));
        if event.id.is_empty() || !is_recent {
            return Err(NotSigned);
        }
        let payment = event.data;
        let refused = || Decline {
            message: payment.response_summary.clone(),
            code: payment.response_code.clone(),
            is_flagged: payment.risk.flagged,
        };
        let warned = payment.risk.flagged.then(|| Decline {
            is_flagged: true,
            ..Decline::default()
        });
        let (change, refusal) = match &*event.kind {
            "payment_approved" => (Some(Change::Became(Status::Held)), warned),
            "payment_captured" => {
                let taken = match payment.balances.total_captured {
                    taken @ 1.. => taken,
                    _ => payment.amount,
                };
                (Some(Change::Captured(taken)), warned)
            }
            "payment_capture_declined" => (Some(Change::CaptureRefused(refused())), None),
            "payment_voided" | "payment_canceled" | "payment_expired" => {
                (Some(Change::Became(Status::Canceled)), warned)
            }
            "payment_pending" => (Some(Change::Became(Status::RequiresAction)), warned),
            "payment_declined" | "payment_authentication_failed" => {
                let refusal = refused();
                let says_why = !refusal.message.is_empty() || refusal.is_flagged;
                let change = Change::Became(Status::RequiresPaymentMethod);
                (Some(change), says_why.then_some(refusal))
            }
            _ => (None, warned),
        };
        Ok(Notice {
            id: event.id,
            kind: event.kind,
            card: payment.id,
            change,
            refusal,
        })
    }
}

/// Mistakes in a request that the holder of the card can do something about.
fn is_about_the_card(code: &str) -> bool {
    ["card_", "cvv_", "token_"].iter().any(|about| code.starts_with(about))
}

#[async_trait]
impl ByToken for Checkout {
    async fn hold(&self, hold: &NewHold<'_>, token: &Token<'_>) -> Result<Card> {
        let metadata = hold
            .metadata
            .iter()
            .map(|(name, value)| ((*name).to_owned(), json!(value)));
        let metadata: serde_json::Map<_, _> = metadata.collect();
        let mut body = json!({
            "source": { "type": "token", "token": token.token },
            "amount": hold.amount,
            "currency": hold.currency,
            "capture": false,
            "processing_channel_id": self.channel,
            "3ds": { "enabled": true },
            "success_url": token.success_url,
            "failure_url": token.failure_url,
            "payment_type": "Regular",
            "reference": token.reference,
            "description": hold.description,
            "metadata": metadata,
        });
        if !token.payer.is_empty() {
            body["customer"] = json!({ "name": token.payer });
        }
        let request = client::post(self.url("/payments")).json(body);
        let answer = self.send(request.header("cko-idempotency-key", &hold.key)).await?;
        let mut payment: Payment = answer.read();
        if payment.id.is_empty() {
            let Mistake { error_codes, .. } = answer.read();
            let mut codes = error_codes.into_iter().filter(|_| answer.status == 422);
            return Err(match codes.find(|code| is_about_the_card(code)) {
                Some(code) => Error::Declined(Decline {
                    message: code.replace('_', " "),
                    code,
                    is_flagged: false,
                }),
                None => answer.failed("/payments"),
            });
        }
        let redirect_url = std::mem::take(&mut payment.links.redirect.href);
        let refusal = declined(&payment.response_code, &payment.response_summary);
        let card = payment.card();
        match card.status {
            Status::RequiresAction => Ok(Card { redirect_url, ..card }),
            Status::Held if card.is_good() => Ok(card),
            Status::Held => {
                // The bank agreed and the risk checks did not. The holder gets the money back at once.
                self.release(&card.id, &hold.key).await?;
                Err(Error::Declined(Decline {
                    message: format!("flagged by the risk checks ({})", refusal.message),
                    is_flagged: true,
                    ..refusal
                }))
            }
            _ => Err(Error::Declined(refusal)),
        }
    }
}
