//! A payment before anything is booked with it.
//!
//! With some providers the browser confirms a card by itself, with the secret it gets here. With the others it brings a
//! token for the card, the money is held here, and the browser may have to go to the bank first:
//!
//! ```text
//! authorise ──> held
//!           └─> the bank asks ──> the browser comes back to the checkout ──> state ──> held | refused
//! ```
//!
//! A refused card can be given again, or another one, as long as the payment is open.

use std::sync::Arc;

use abeds_auth::retail::{Permission, RetailPrincipal};
use abeds_db::Result;
use abeds_db::retail_payments::{self, ABORTED, NewPayment, OPEN, Part, Payment};
use abeds_foundation::error::{ApiError, Code};
use abeds_foundation::url::query_escape;
use abeds_payments::{Card, Decline, Error as CardError, NewHold, Status, Token, to_minor};
use laravel::db;
use serde::{Deserialize, Serialize};

use super::{ABANDONED_AFTER, CardCharge, FLAGGED, TOLERANCE, Waiting};
use super::{closed, note, note_refusal, own_payment, refusal};
use crate::bookings::{LeadGuest, special_requests};
use crate::input::invalid;
use crate::{RetailService, no_such, reach, refused, require};

const MAX_CARDS: usize = 4;
const LEAST: f64 = 1.0;

// Counted in bytes, like every length of a form.
const MAX_TOKEN: usize = 200;
const MAX_NAME: usize = 100;

/// How the checkout may let the agent pay.
#[derive(Debug, Serialize)]
pub struct PaymentOptions {
    pub card_enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gateway: Option<&'static str>,
    /// Loads the provider's form.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub publishable_key: Option<String>,
    pub max_parts: usize,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct NewCardPayment {
    pub quote_id: String,
    pub guest: LeadGuest,
    pub special_requests: String,
    /// What each card pays. One card pays all when there is none.
    pub parts: Vec<f64>,
}

/// What the browser needs to have the cards confirmed.
#[derive(Debug, Serialize)]
pub struct PaymentPage {
    pub session_id: String,
    pub publishable_key: String,
    pub gateway: &'static str,
    pub currency: String,
    pub total: f64,
    pub card_commission_mode: &'static str,
    /// What the agency gets back of the total.
    pub commission_refund: f64,
    pub parts: Vec<CardToConfirm>,
}

#[derive(Debug, Serialize)]
pub struct CardToConfirm {
    pub seq: i64,
    pub amount: f64,
    /// Empty when the provider works with tokens.
    pub client_secret: String,
}

/// A card that the browser gave to the provider.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct CardToken {
    pub token: String,
    /// Whose card it is.
    pub name: String,
}

/// Where one card stands, in the provider's words: `requires_capture` is a card that is held.
#[derive(Debug, Serialize)]
pub struct CardPage {
    pub seq: i64,
    pub status: &'static str,
    /// Where the browser has to go before the card can be held.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub redirect_url: String,
    /// Why it was refused.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reason: String,
    #[serde(rename = "risk_flagged", skip_serializing_if = "std::ops::Not::not")]
    pub is_flagged: bool,
}

impl CardPage {
    fn new(seq: i64, status: Status) -> Self {
        Self {
            seq,
            status: status.as_str(),
            redirect_url: String::new(),
            reason: String::new(),
            is_flagged: false,
        }
    }
}

impl RetailService {
    #[must_use]
    pub fn payment_options(&self) -> PaymentOptions {
        let gateway = self.cards.as_ref().map(|cards| &cards.gateway);
        PaymentOptions {
            card_enabled: gateway.is_some(),
            gateway: gateway.map(|gateway| gateway.name()),
            publishable_key: gateway.map(|gateway| gateway.publishable_key().to_owned()),
            max_parts: MAX_CARDS,
        }
    }

    /// Opens a payment for a quote. The quote stays bookable, and only completing the payment takes it.
    pub async fn open_payment(&self, who: &RetailPrincipal, new: NewCardPayment) -> Result<PaymentPage> {
        let cards = self.cards()?;
        require(who, Permission::Book)?;
        let guest = new.guest.checked()?;
        let requests = special_requests(&new.special_requests)?;
        let owner = who.user.id.to_string();
        let now = (self.clock)();
        let quote = self
            .quotes
            .change(&new.quote_id, &owner, now, |quote| quote.page.clone());
        let quote = quote.ok_or_else(|| {
            let message = "this quote has expired or was already used; quote the rate again";
            refused(ApiError::not_found(message))
        })?;
        let currency = quote.currency.clone();
        let agency = reach(who, who.user.agency_id).await?;
        let charge = CardCharge::of(&agency.card_commission_mode, &quote.price);
        let amounts = split(new.parts, charge.amount, &currency)?;

        let id = format!("ps_{}", hex::encode(rand::random::<[u8; 16]>()));
        let mut parts = Vec::with_capacity(amounts.len());
        let mut to_confirm = Vec::with_capacity(amounts.len());
        for (seq, amount) in (1..).zip(amounts) {
            let hold = NewHold {
                amount: to_minor(amount, &currency),
                currency: &currency,
                description: format!("ArabiaBeds {} {}", quote.hotel_name, quote.checkin),
                metadata: metadata(&id, seq, who.user.agency_id),
                key: format!("{id}-auth-{seq}"),
            };
            let card = match cards.gateway.open(&hold).await {
                Ok(card) => card,
                Err(error) => {
                    self.release(&id, &parts).await;
                    return Err(refused(refusal("the card payment could not be started", error)));
                }
            };
            parts.push(Part {
                seq,
                gateway_ref: card.id,
                amount,
                currency: currency.clone(),
                status: card.status.as_str().to_owned(),
                ..Part::default()
            });
            to_confirm.push(CardToConfirm {
                seq,
                amount,
                client_secret: card.client_secret,
            });
        }
        let payment = NewPayment {
            id: &id,
            agency_id: who.user.agency_id,
            user_id: who.user.id,
            quote_id: &quote.quote_id,
            gateway: cards.gateway.name(),
            currency: &currency,
            total: charge.amount,
            parts: &parts,
        };
        if let Err(error) = db::transaction(async |tx| retail_payments::open(tx, &payment).await).await {
            self.release(&id, &parts).await;
            tracing::error!(%error, "a card payment is not written down");
            let message = "the card payment could not be started; nothing was charged";
            return Err(refused(ApiError::new(Code::Internal, message)));
        }
        let waiting = Waiting {
            quote_id: quote.quote_id.clone(),
            guest,
            requests,
            charge,
        };
        let expires_at = now + ABANDONED_AFTER;
        cards.open.keep(id.clone(), &owner, expires_at, waiting, now);
        Ok(PaymentPage {
            session_id: id,
            publishable_key: cards.gateway.publishable_key().to_owned(),
            gateway: cards.gateway.name(),
            currency,
            total: charge.amount,
            card_commission_mode: charge.mode,
            commission_refund: charge.commission,
            parts: to_confirm,
        })
    }

    /// Holds the money on one card, with the token the browser got for it. It runs to its end, also when the agent
    /// closes the page: a hold we know nothing of could not be given free.
    pub async fn authorise_card(
        self: &Arc<Self>,
        who: &RetailPrincipal,
        payment_id: &str,
        seq: i64,
        card: CardToken,
    ) -> Result<CardPage> {
        if let Some(cards) = &self.cards
            && cards.gateway.by_token().is_none()
        {
            let message = "this payment gateway confirms cards in the browser";
            return Err(refused(ApiError::new(Code::NotSupported, message)));
        }
        let (payment, part) = self.open_card(who, payment_id, seq).await?;
        let token = card.token.trim().to_owned();
        if token.is_empty() || token.len() > MAX_TOKEN {
            return Err(invalid("token", "the card could not be read; enter it again"));
        }
        let name = card.name.trim();
        let payer = name[..name.floor_char_boundary(MAX_NAME)].to_owned();
        let (service, owner) = (Arc::clone(self), who.user.id.to_string());
        let work = async move { service.hold(&payment, part, &owner, &token, &payer).await };
        abeds_db::to_the_end(work).await?
    }

    async fn hold(&self, payment: &Payment, part: Part, owner: &str, token: &str, payer: &str) -> Result<CardPage> {
        let cards = self.cards()?;
        let gateway = cards.gateway.by_token().expect("it was checked before");
        let Waiting { quote_id, .. } = cards
            .open
            .get(&payment.id, owner, (self.clock)())
            .ok_or_else(|| refused(ApiError::not_found("this payment expired; start it again")))?;
        let Part {
            seq,
            gateway_ref,
            amount,
            currency,
            ..
        } = &part;
        // After a second click, or when the first answer was lost.
        if cards.gateway.find(gateway_ref).await.is_ok_and(|card| card.is_good()) {
            return Ok(CardPage::new(*seq, Status::Held));
        }

        let back = |outcome| {
            let (site, quote, id) = (&cards.site, query_escape(&quote_id), query_escape(&payment.id));
            format!("{site}/checkout?q={quote}&ps={id}&part={seq}&pay={outcome}")
        };
        let end = token.floor_char_boundary(token.len().saturating_sub(16));
        let hold = NewHold {
            amount: to_minor(*amount, currency),
            currency,
            description: "ArabiaBeds retail booking".to_owned(),
            metadata: metadata(&payment.id, *seq, payment.agency_id),
            // The same card held twice is one payment, and another card is another one.
            key: format!("{}-pay-{seq}-{}", payment.id, &token[end..]),
        };
        let token = Token {
            token,
            reference: gateway_ref,
            payer,
            success_url: back("ok"),
            failure_url: back("failed"),
        };
        let card = match gateway.hold(&hold, &token).await {
            Ok(card) => card,
            Err(error) => {
                let decline = match &error {
                    CardError::Declined(decline) => Some(decline.clone()),
                    CardError::Failed(_) => None,
                };
                let refusal = refusal("the card payment could not be started", error);
                return Err(refused(match decline {
                    Some(decline) => {
                        note_refusal(gateway_ref, &decline).await;
                        refusal.with_detail("part", seq)
                    }
                    None => refusal,
                }));
            }
        };
        let renamed = retail_payments::rename(gateway_ref, &card.id).await;
        if !matches!(renamed, Ok(true)) {
            tracing::error!(
                payment.id,
                card.id,
                ?renamed,
                "a held card is not written down and is given free"
            );
            let key = format!("{}-release-{seq}", payment.id);
            if let Err(error) = cards.gateway.release(&card.id, &key).await {
                tracing::error!(%error, card.id, "a card is still held; free it at the provider");
            }
            let message = "the card payment could not be recorded; nothing was charged";
            return Err(refused(ApiError::new(Code::Internal, message)));
        }
        note(&card).await;
        // An earlier card may have been refused here.
        note_refusal(&card.id, &Decline::default()).await;
        Ok(CardPage {
            redirect_url: card.redirect_url,
            ..CardPage::new(*seq, card.status)
        })
    }

    /// Where one card stands: what the browser asks when it comes back from the bank.
    pub async fn card(&self, who: &RetailPrincipal, payment_id: &str, seq: i64) -> Result<CardPage> {
        let (payment, part) = self.open_card(who, payment_id, seq).await?;
        let cards = self.cards()?;
        let found = cards.gateway.find(&part.gateway_ref).await;
        let card = found.map_err(|error| refused(refusal("the card payment could not be checked", error)))?;
        note(&card).await;
        let Card { status, refusal, .. } = card;
        let Some(refusal) = refusal else {
            return Ok(CardPage::new(seq, status));
        };
        note_refusal(&part.gateway_ref, &refusal).await;
        if refusal.is_flagged {
            self.release(&payment.id, &[part]).await;
        }
        Ok(CardPage {
            reason: if refusal.is_flagged {
                FLAGGED.to_owned()
            } else {
                refusal.message
            },
            is_flagged: refusal.is_flagged,
            ..CardPage::new(seq, Status::RequiresPaymentMethod)
        })
    }

    /// Ends a payment the agent does not want to go on with. It runs to its end: a page that is closed asks for this
    /// with its last breath, and nobody looks for the holds of a payment that has ended.
    pub async fn abort_payment(self: &Arc<Self>, who: &RetailPrincipal, id: &str) -> Result<()> {
        self.cards()?;
        own_payment(who, id).await?;
        let (service, id) = (Arc::clone(self), id.to_owned());
        let work = async move { service.abort(&id, None).await };
        match abeds_db::to_the_end(work).await?? {
            true => Ok(()),
            false => Err(closed("this payment can no longer be aborted")),
        }
    }

    /// Ends a payment that nobody went on with: a closed page, a lost connection, a restart.
    pub(super) async fn abandon(&self, id: &str) -> Result<()> {
        self.abort(id, Some("abandoned: never completed")).await?;
        Ok(())
    }

    /// `false` when the payment is not open any more.
    async fn abort(&self, id: &str, reason: Option<&str>) -> Result<bool> {
        let is_aborted = retail_payments::advance(id, &[OPEN], ABORTED, reason).await?;
        if is_aborted {
            self.give_free(id).await;
        }
        Ok(is_aborted)
    }

    async fn open_card(&self, who: &RetailPrincipal, payment_id: &str, seq: i64) -> Result<(Payment, Part)> {
        self.cards()?;
        let payment = own_payment(who, payment_id).await?;
        if payment.status != OPEN {
            return Err(closed("this payment is closed"));
        }
        let part = payment.parts.iter().find(|part| part.seq == seq).cloned();
        let part = part.ok_or_else(|| no_such("card in this payment"))?;
        Ok((payment, part))
    }
}

/// What every card pays, checked against the total.
fn split(parts: Vec<f64>, total: f64, currency: &str) -> Result<Vec<f64>> {
    if parts.is_empty() {
        return Ok(vec![total]);
    }
    if parts.len() > MAX_CARDS {
        let message = "a payment can be split across at most 4 cards";
        return Err(invalid("parts", message));
    }
    let is_whole_cents = |amount: f64| (amount - abeds_search::round2(amount)).abs() <= 1e-9;
    if !parts.iter().all(|amount| *amount >= LEAST && is_whole_cents(*amount)) {
        let message = "every card must pay at least 1, in at most two decimals";
        return Err(invalid("parts", message));
    }
    let sum = parts.iter().fold(0.0, |sum, amount| sum + amount);
    if (sum - total).abs() > TOLERANCE {
        let message = format!("the cards must add up to the total of {total:.2} {currency}");
        return Err(invalid("parts", message));
    }
    Ok(parts)
}

/// What our people see next to a payment at the provider.
fn metadata(payment_id: &str, seq: i64, agency_id: i64) -> Vec<(&'static str, String)> {
    vec![
        ("payment_session", payment_id.to_owned()),
        ("part", seq.to_string()),
        ("agency_id", agency_id.to_string()),
    ]
}
