//! A card provider that is not there. It behaves like the fake one of the Go service (`internal/payments/fake.go`), down
//! to its ids, and writes down what it was asked. What the browser, the bank and the provider itself do are the events of
//! a recording: see `parity/goldens/retail_cards`.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard};

use abeds_payments::{ByToken, Capture, Card, Change, Decline, Error, Gateway, NewHold, NotSigned, Notice, Result};
use abeds_payments::{Status, Token};
use async_trait::async_trait;
use jiff::Timestamp;
use laravel::http::HeaderMap;
use serde::Deserialize;
use tokio::sync::Notify;

/// It is one of two kinds, and can become the other one between two payments.
#[derive(Default)]
pub struct CardProvider {
    state: Mutex<State>,
    /// It has come to the call that [waits](Self::waits_at).
    pub was_asked: Notify,
    pub may_answer: Notify,
}

#[derive(Default)]
struct State {
    /// The browser gets a token for a card. Otherwise it confirms the card by itself.
    is_by_token: bool,
    count: usize,
    cards: HashMap<String, Known>,
    asked: Vec<String>,
    /// What becomes of the next calls of a kind.
    fails: HashMap<String, VecDeque<String>>,
    /// Captures are accepted, and carried out later.
    is_capturing_late: bool,
    /// Those that are accepted: their amount, and whether they were refused since.
    captures: HashMap<String, (i64, bool)>,
    refunds: HashMap<String, i64>,
    waits_at: Option<&'static str>,
}

/// A card with all the provider knows of it, also what it does not tell at the moment.
#[derive(Default)]
struct Known {
    card: Card,
    refusal: Decline,
}

impl Known {
    /// As the real providers are read: a refusal belongs to a card that is not held, and a warning to one that is.
    fn seen(&self) -> Card {
        let Decline {
            message, is_flagged, ..
        } = &self.refusal;
        let refusal = match self.card.status {
            Status::Held if *is_flagged => Some(Decline {
                message: "flagged by the risk checks".to_owned(),
                ..self.refusal.clone()
            }),
            Status::RequiresPaymentMethod if !message.is_empty() => Some(Decline {
                is_flagged: false,
                ..self.refusal.clone()
            }),
            _ => None,
        };
        Card {
            refusal,
            ..self.card.clone()
        }
    }
}

/// What the provider sends by itself.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Sent {
    card: String,
    kind: String,
    status: String,
    amount: i64,
    capture_declined: bool,
    reason: String,
    code: String,
    flagged: bool,
}

fn decline(message: &str, code: &str) -> Decline {
    Decline {
        message: message.to_owned(),
        code: code.to_owned(),
        is_flagged: false,
    }
}

fn failed(message: &str) -> Error {
    Error::Failed(message.to_owned())
}

fn about(hold: &NewHold) -> String {
    let fields: BTreeSet<String> = hold
        .metadata
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    fields.into_iter().collect::<Vec<_>>().join(" ")
}

impl State {
    fn known(&mut self, id: &str) -> Result<&mut Known> {
        self.cards.get_mut(id).ok_or_else(|| failed("no such card"))
    }

    fn card(&mut self, id: &str) -> Result<&mut Card> {
        Ok(&mut self.known(id)?.card)
    }

    fn add(&mut self, card: &Card) {
        let known = Known {
            card: card.clone(),
            refusal: Decline::default(),
        };
        self.cards.insert(card.id.clone(), known);
    }

    /// The failure that the recording has for the next call of this kind.
    fn failure(&mut self, call: &str) -> Option<String> {
        let next = self.fails.get_mut(call)?.pop_front()?;
        (!next.is_empty()).then_some(next)
    }

    fn fail(&mut self, call: &str) -> Result<()> {
        match self.failure(call).as_deref() {
            None => Ok(()),
            Some("declined") => Err(Error::Declined(decline("Do not <honour>", "20005"))),
            Some("ended") => Err(Error::Declined(decline("The hold has ended", "expired"))),
            Some(_) => Err(failed("the provider does not answer")),
        }
    }
}

impl CardProvider {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// A card that was given before the test.
    pub fn holds(&self, id: &str, amount: i64) {
        self.state().add(&Card {
            id: id.to_owned(),
            status: Status::Held,
            amount,
            ..Card::default()
        });
    }

    /// Becomes this kind of provider. The next card has the number after `count`.
    pub fn go_on_as(&self, is_by_token: bool, count: usize) {
        let mut state = self.state();
        (state.is_by_token, state.count) = (is_by_token, count);
    }

    /// What it was asked since the last time. What is left of a failure is forgotten.
    pub fn asked(&self) -> Vec<String> {
        let mut state = self.state();
        state.fails.clear();
        std::mem::take(&mut state.asked)
    }

    /// The next call of this kind waits until the test lets it go on.
    pub fn waits_at(&self, call: &'static str) {
        self.state().waits_at = Some(call);
    }

    async fn wait(&self, call: &str) {
        let waits = self.state().waits_at.take_if(|waits_at| *waits_at == call);
        if waits.is_some() {
            self.was_asked.notify_one();
            self.may_answer.notified().await;
        }
    }

    /// Something happens outside of the service.
    pub fn happens(&self, event: &[String]) {
        let mut state = self.state();
        let words: Vec<&str> = event.iter().map(String::as_str).collect();
        match words[..] {
            ["pending", yes] => state.is_capturing_late = yes == "yes",
            ["fail", call, ref next @ ..] => {
                let next = next.iter().map(ToString::to_string).collect();
                state.fails.insert(call.to_owned(), next);
            }
            ["given", id, status, amount, refunded] => {
                state.add(&Card {
                    id: id.to_owned(),
                    status: if status == "succeeded" {
                        Status::Captured
                    } else {
                        Status::Held
                    },
                    amount: amount.parse().unwrap(),
                    ..Card::default()
                });
                state.refunds.insert(id.to_owned(), refunded.parse().unwrap());
            }
            ["finish", id, takes] => {
                let Some((amount, is_refused)) = state.captures.get_mut(id) else {
                    return;
                };
                if takes != "yes" {
                    *is_refused = true;
                    return;
                }
                let amount = *amount;
                state.captures.remove(id);
                let card = state.card(id).unwrap();
                (card.status, card.amount) = (Status::Captured, amount);
            }
            [event, id, ref more @ ..] => {
                let Ok(Known { card, refusal }) = state.known(id) else {
                    return;
                };
                match (event, more) {
                    ("confirm", _) => {
                        card.status = Status::Held;
                        (card.brand, card.last4) = ("visa".to_owned(), "4242".to_owned());
                    }
                    ("decline", _) => {
                        card.status = Status::RequiresPaymentMethod;
                        (refusal.message, refusal.code) = ("Insufficient funds".to_owned(), "20051".to_owned());
                    }
                    ("flag", _) => (refusal.is_flagged, refusal.code) = (true, "10000".to_owned()),
                    ("amount", _) => card.amount += 100,
                    ("expire", _) => card.status = Status::Canceled,
                    ("bank", ["yes"]) => card.status = Status::Held,
                    ("bank", _) => {
                        card.status = Status::RequiresPaymentMethod;
                        refusal.message = "3-D Secure authentication failed".to_owned();
                    }
                    _ => panic!("no such event: {event}"),
                }
            }
            _ => panic!("no such event: {words:?}"),
        }
    }
}

#[async_trait]
impl Gateway for CardProvider {
    fn name(&self) -> &'static str {
        if self.state().is_by_token { "faketoken" } else { "fake" }
    }

    fn publishable_key(&self) -> &str {
        "pk_fake"
    }

    fn by_token(&self) -> Option<&dyn ByToken> {
        if self.state().is_by_token { Some(self) } else { None }
    }

    async fn open(&self, hold: &NewHold<'_>) -> Result<Card> {
        let mut state = self.state();
        let NewHold {
            amount,
            currency,
            description,
            key,
            ..
        } = hold;
        let call = format!("open {amount} {currency} {description:?} {} {key}", about(hold));
        state.asked.push(call);
        state.fail("open")?;
        state.count += 1;
        let id = format!("pi_fake_{}", state.count);
        let card = Card {
            id: id.clone(),
            status: Status::RequiresPaymentMethod,
            amount: *amount,
            ..Card::default()
        };
        state.add(&card);
        let client_secret = if state.is_by_token {
            String::new()
        } else {
            format!("{id}_secret")
        };
        Ok(Card { client_secret, ..card })
    }

    async fn find(&self, id: &str) -> Result<Card> {
        let mut state = self.state();
        state.fail("find")?;
        Ok(state.known(id)?.seen())
    }

    async fn capture(&self, id: &str, amount: i64, key: &str) -> Result<Capture> {
        let mut state = self.state();
        state.asked.push(format!("capture {id} {amount} {key}"));
        match state.failure("capture").as_deref() {
            None => {}
            Some("declined") => {
                return Ok(Capture::Refused {
                    decline: decline("Do not <honour>", "20005"),
                    is_held: true,
                });
            }
            Some("ended") => {
                return Ok(Capture::Refused {
                    decline: decline("The hold has ended", "expired"),
                    is_held: false,
                });
            }
            Some(_) => return Err(failed("the provider does not answer")),
        }
        let is_late = state.is_capturing_late;
        let card = state.card(id)?;
        if card.status != Status::Held {
            return Err(failed("nothing is held"));
        }
        if is_late {
            state.captures.insert(id.to_owned(), (amount, false));
            return Ok(Capture::Pending);
        }
        (card.status, card.amount) = (Status::Captured, amount);
        Ok(Capture::Taken(card.clone()))
    }

    async fn captured(&self, id: &str) -> Result<Capture> {
        let mut state = self.state();
        let card = state.card(id)?.clone();
        Ok(match state.captures.get(id) {
            _ if card.status == Status::Captured => Capture::Taken(card),
            Some((_, false)) => Capture::Pending,
            _ => Capture::Refused {
                decline: decline("Capture declined", "20006"),
                is_held: card.status != Status::Canceled,
            },
        })
    }

    async fn release(&self, id: &str, key: &str) -> Result<()> {
        self.wait("release").await;
        let mut state = self.state();
        state.asked.push(format!("release {id} {key}"));
        state.fail("release")?;
        let card = state.card(id)?;
        if card.status == Status::Captured {
            return Err(failed("the card is charged"));
        }
        card.status = Status::Canceled;
        Ok(())
    }

    async fn refund(&self, id: &str, amount: i64, key: &str) -> Result<()> {
        let mut state = self.state();
        state.asked.push(format!("refund {id} {amount} {key}"));
        state.fail("refund")?;
        let before = state.refunds.get(id).copied().unwrap_or_default();
        let card = state.card(id)?;
        if card.status != Status::Captured || before + amount > card.amount {
            return Err(failed("that much was never taken"));
        }
        state.refunds.insert(id.to_owned(), before + amount);
        Ok(())
    }

    fn notice(&self, headers: &HeaderMap, body: &[u8], _: Timestamp) -> Result<Notice, NotSigned> {
        if headers
            .get("stripe-signature")
            .is_none_or(|signature| signature != "signed")
        {
            return Err(NotSigned);
        }
        let sent: Sent = serde_json::from_slice(body).map_err(|_| NotSigned)?;
        let refusal = Decline {
            message: sent.reason,
            code: sent.code,
            is_flagged: sent.flagged,
        };
        let status = serde_json::from_value(sent.status.clone().into()).unwrap();
        let change = match status {
            _ if sent.capture_declined => Some(Change::CaptureRefused(refusal.clone())),
            Status::Captured => Some(Change::Captured(sent.amount)),
            _ if sent.status.is_empty() => None,
            status => Some(Change::Became(status)),
        };
        Ok(Notice {
            id: "evt".to_owned(),
            kind: sent.kind,
            card: sent.card,
            change,
            refusal: Some(refusal).filter(|refusal| !refusal.message.is_empty() || refusal.is_flagged),
        })
    }
}

#[async_trait]
impl ByToken for CardProvider {
    async fn hold(&self, hold: &NewHold<'_>, token: &Token<'_>) -> Result<Card> {
        self.wait("hold").await;
        let mut state = self.state();
        let NewHold {
            amount,
            currency,
            description,
            key,
            ..
        } = hold;
        let Token {
            token,
            reference,
            payer,
            success_url,
            failure_url,
        } = token;
        let about = about(hold);
        state.asked.push(format!(
            "hold {reference} {token} {amount} {currency} {description:?} {payer:?} {about} {success_url} {failure_url} {key}"
        ));
        state.card(reference)?;
        let status = match *token {
            "tok_ok" => Status::Held,
            "tok_3ds" => Status::RequiresAction,
            "tok_decline" => return Err(Error::Declined(decline("Declined - Do Not Honour", "20005"))),
            "tok_flagged" => {
                let refusal = decline("flagged by the risk checks (Approved)", "10000");
                return Err(Error::Declined(Decline {
                    is_flagged: true,
                    ..refusal
                }));
            }
            _ => return Err(failed("no such token")),
        };
        state.count += 1;
        let id = format!("pay_fake_{}", state.count);
        let card = Card {
            id: id.clone(),
            status,
            amount: *amount,
            brand: "visa".to_owned(),
            last4: "4242".to_owned(),
            ..Card::default()
        };
        state.cards.remove(*reference);
        state.add(&card);
        Ok(match status {
            Status::RequiresAction => Card {
                redirect_url: format!("https://3ds.fake/{id}"),
                ..card
            },
            _ => card,
        })
    }
}
