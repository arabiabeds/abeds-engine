//! Stripe, over its plain HTTP API: forms go in, JSON comes out.
//!
//! A payment is a `PaymentIntent` that is captured by hand. The browser confirms it with Stripe's own script and the
//! client secret, also when the bank asks something.

use abeds_foundation::decode::decode;
use async_trait::async_trait;
use jiff::Timestamp;
use laravel::http::HeaderMap;
use laravel::http::client::{self, PendingRequest};
use serde::Deserialize;

use crate::{Capture, Card, Change, Decline, Error, Gateway, NewHold, NotSigned, Notice, Result, Status};
use crate::{header, is_recent, is_signed};

const API: &str = "https://api.stripe.com/v1";
const SIGNATURE: &str = "stripe-signature";

pub struct Stripe {
    pub secret_key: String,
    pub publishable_key: String,
    /// Signs the notices. Without one they are all refused.
    pub webhook_secret: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Intent {
    id: String,
    status: Status,
    amount: i64,
    client_secret: String,
    /// Only an id, unless the request asks for all of it.
    payment_method: PaymentMethod,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct PaymentMethod {
    card: CardOnFile,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct CardOnFile {
    brand: String,
    last4: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Refused {
    error: Reason,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Reason {
    #[serde(rename = "type")]
    kind: String,
    code: String,
    message: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Event {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    data: EventData,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct EventData {
    object: EventObject,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct EventObject {
    id: String,
    /// What it is.
    object: String,
    status: Status,
    amount_received: i64,
}

impl Stripe {
    async fn send(&self, request: PendingRequest) -> Result<Intent> {
        let answer = request.basic_auth(&self.secret_key, "").send().await;
        let answer = answer.map_err(|error| Error::Failed(format!("stripe: {error}")))?;
        let status = answer.status().as_u16();
        if !answer.successful() {
            let Reason { kind, code, message } = decode::<Refused>(answer.bytes())
                .unwrap_or_else(|unreadable| unreadable.partial)
                .error;
            // Only this is about the card. Everything else is a mistake of ours, or Stripe's.
            if kind == "card_error" || status == 402 {
                return Err(Error::Declined(Decline {
                    message,
                    ..Decline::default()
                }));
            }
            return Err(Error::Failed(format!("stripe: {status} {code} {message}")));
        }
        // A field we cannot read must not hide that the money was taken.
        let intent = decode::<Intent>(answer.bytes()).unwrap_or_else(|unreadable| unreadable.partial);
        if intent.id.is_empty() {
            return Err(Error::Failed(format!("stripe: {status}, unreadable answer")));
        }
        Ok(intent)
    }

    async fn read(&self, id: &str) -> Result<Intent> {
        let request = client::get(format!("{API}/payment_intents/{{id}}")).url_parameters([("id", id)]);
        self.send(request.query([("expand[]", "payment_method")])).await
    }

    fn post(&self, path: &str, id: &str, key: &str) -> PendingRequest {
        client::post(format!("{API}{path}"))
            .url_parameters([("id", id)])
            .header("idempotency-key", key)
    }
}

#[async_trait]
impl Gateway for Stripe {
    fn name(&self) -> &'static str {
        "stripe"
    }

    fn publishable_key(&self) -> &str {
        &self.publishable_key
    }

    async fn open(&self, hold: &NewHold<'_>) -> Result<Card> {
        let mut form = vec![
            ("amount".to_owned(), hold.amount.to_string()),
            ("currency".to_owned(), hold.currency.to_ascii_lowercase()),
            ("capture_method".to_owned(), "manual".to_owned()),
            ("payment_method_types[]".to_owned(), "card".to_owned()),
            ("description".to_owned(), hold.description.clone()),
        ];
        let metadata = hold.metadata.iter();
        form.extend(metadata.map(|(name, value)| (format!("metadata[{name}]"), value.clone())));
        let request = client::post(format!("{API}/payment_intents")).header("idempotency-key", &hold.key);
        let mut intent = self.send(request.form(form)).await?;
        let client_secret = std::mem::take(&mut intent.client_secret);
        Ok(Card {
            client_secret,
            ..intent.card()
        })
    }

    async fn find(&self, id: &str) -> Result<Card> {
        self.read(id).await.map(Intent::card)
    }

    async fn capture(&self, id: &str, amount: i64, key: &str) -> Result<Capture> {
        let request = self.post("/payment_intents/{id}/capture", id, key);
        let captured = self.send(request.form([("amount_to_capture", amount)])).await;
        match captured {
            Ok(intent) => Ok(intent.captured()),
            Err(Error::Declined(decline)) => Ok(Capture::Refused { decline, is_held: true }),
            // Its answer may be all that was lost.
            Err(error) => match self.captured(id).await {
                Ok(taken @ Capture::Taken(_)) => Ok(taken),
                _ => Err(error),
            },
        }
    }

    async fn captured(&self, id: &str) -> Result<Capture> {
        self.read(id).await.map(Intent::captured)
    }

    async fn release(&self, id: &str, key: &str) -> Result<()> {
        let released = self.send(self.post("/payment_intents/{id}/cancel", id, key)).await;
        let Err(error) = released else {
            return Ok(());
        };
        // It may have been free already.
        match self.find(id).await {
            Ok(card) if card.status == Status::Canceled => Ok(()),
            _ => Err(error),
        }
    }

    async fn refund(&self, id: &str, amount: i64, key: &str) -> Result<()> {
        let request = client::post(format!("{API}/refunds")).header("idempotency-key", key);
        let form = [("payment_intent", id.to_owned()), ("amount", amount.to_string())];
        // A refund has an id too, and that is all we need of it.
        self.send(request.form(form)).await.map(drop)
    }

    /// `Stripe-Signature` is `t=<seconds>,v1=<signature>`, with several signatures while the secret is changed.
    fn notice(&self, headers: &HeaderMap, body: &[u8], now: Timestamp) -> Result<Notice, NotSigned> {
        let signature = header(headers, SIGNATURE);
        let parts = || signature.split(',').filter_map(|part| part.trim().split_once('='));
        let (_, time) = parts().rfind(|(name, _)| *name == "t").ok_or(NotSigned)?;
        let at = time.parse().ok().and_then(|at| Timestamp::from_second(at).ok());
        let is_signed = parts()
            .filter(|(name, _)| *name == "v1")
            .any(|(_, signature)| is_signed(&self.webhook_secret, &[time.as_bytes(), b".", body], signature));
        if !is_signed || !at.is_some_and(|at| is_recent(at, now)) {
            return Err(NotSigned);
        }
        let Event { id, kind, data } = decode(body).map_err(|_| NotSigned)?;
        let intent = Some(data.object).filter(|object| object.object == "payment_intent");
        Ok(Notice {
            id,
            kind,
            change: intent.as_ref().and_then(|intent| match intent.status {
                Status::Captured => Some(Change::Captured(intent.amount_received)),
                Status::Unknown => None,
                status => Some(Change::Became(status)),
            }),
            card: intent.map(|intent| intent.id).unwrap_or_default(),
            refusal: None,
        })
    }
}

impl Intent {
    fn card(self) -> Card {
        let CardOnFile { brand, last4 } = self.payment_method.card;
        Card {
            id: self.id,
            status: self.status,
            amount: self.amount,
            brand,
            last4,
            ..Card::default()
        }
    }

    fn captured(self) -> Capture {
        match self.status {
            Status::Captured => Capture::Taken(self.card()),
            Status::Processing => Capture::Pending,
            status => Capture::Refused {
                decline: Decline {
                    message: "the card was not charged".to_owned(),
                    code: status.as_str().to_owned(),
                    is_flagged: false,
                },
                is_held: status != Status::Canceled,
            },
        }
    }
}
