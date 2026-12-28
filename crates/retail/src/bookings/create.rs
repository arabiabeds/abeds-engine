//! Books a quote, on credit or with a card payment (see [`payments`](crate::payments)).
//!
//! ```text
//! quote ──> reserve ──────────> platform ──> booked
//!           a pending row and       │   └──> refused       every charge is given back
//!           every level's charge    └──────> not known     the row waits (see `outcome`)
//! ```
//!
//! The money is reserved before the supplier is asked. The other way round two bookings could spend the same credit,
//! and a booking that nobody can pay for is worse than a refusal.
//!
//! From the reservation on everything runs to its end, also when the agent closes the page: a supplier may have booked
//! by then.

use std::sync::Arc;

use abeds_auth::retail::{Permission, RetailPrincipal};
use abeds_booking::{Buyer, CreateRequest, Created, Guest};
use abeds_db::credit::{self, PaidBy, Refusal, hold_chain};
use abeds_db::retail_bookings::{self, CREDIT, CardPayment, Charge, NewRetailBooking};
use abeds_db::{Error, Result, operator_actions, retail_agencies};
use abeds_foundation::error::{ApiError, Code};
use abeds_search::round2;
use abeds_sessionlog::Recorder;
use laravel::db;
use serde::Deserialize;

use super::outcome::reference_of;
use super::page::BookingPage;
use crate::input::{email, invalid};
use crate::letters::watch_credit;
use crate::on_behalf::{ON_BEHALF, name_in};
use crate::payments::CardCharge;
use crate::quote::{Kept, LevelCredit, quoted_by};
use crate::{RetailService, refused, require};

// Counted in bytes, like every length of a form.
const MAX_GUEST_NAME: usize = 100;
const MAX_PHONE: usize = 40;
const MAX_REQUESTS: usize = 1000;

/// How often a reservation starts over because the client that shares its limit with the root agency changed.
const TRIES: usize = 3;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct NewBooking {
    pub quote_id: String,
    pub guest: LeadGuest,
    pub special_requests: String,
    /// [`CREDIT`], also when it is empty. A card has steps of its own.
    pub payment_method: String,
}

/// Who the booking is for. The platform makes up the others of the party.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct LeadGuest {
    pub first_name: String,
    pub last_name: String,
    pub email: String,
    pub phone: String,
}

/// What is booked, for whom, and what pays it.
pub(crate) struct Purchase {
    pub quote: Kept,
    pub guest: LeadGuest,
    pub requests: String,
    /// `None` when it is booked on credit.
    pub card: Option<CardPurchase>,
    /// The booking it takes the place of.
    pub replaces: Option<i64>,
    /// It takes the place of a booking that is none of this site. Whoever moves that one tells the agency of both.
    pub is_change: bool,
    /// The one of our own staff who books it for the agency.
    pub operator: Option<String>,
}

impl Purchase {
    /// Who the agency reads that it was.
    fn actor(&self, who: &RetailPrincipal) -> String {
        match self.operator {
            Some(_) => ON_BEHALF.to_owned(),
            None => who.actor(),
        }
    }
}

/// A card payment whose cards are all held.
pub(crate) struct CardPurchase {
    pub payment_id: String,
    pub charge: CardCharge,
}

impl RetailService {
    /// Books a quote of this user on credit. A quote is good for one try, whatever comes of it.
    pub async fn book(
        self: &Arc<Self>,
        who: &RetailPrincipal,
        recorder: Option<Recorder>,
        new: NewBooking,
    ) -> Result<BookingPage> {
        self.book_as(who, recorder, new, None).await
    }

    /// `operator` is set when one of our own staff books a quote of theirs for the agency of `who`.
    pub(crate) async fn book_as(
        self: &Arc<Self>,
        who: &RetailPrincipal,
        recorder: Option<Recorder>,
        new: NewBooking,
        operator: Option<&str>,
    ) -> Result<BookingPage> {
        let purchase = self.purchase(who, new, operator)?;
        let (service, agent) = (self.clone(), who.clone());
        let work = async move {
            let id = service.reserve(&agent, &purchase).await?;
            service.carry_out(&agent, recorder, id, purchase).await?;
            Ok::<i64, Error>(id)
        };
        let id = abeds_db::to_the_end(work).await??;
        self.booked_page(who, id).await
    }

    /// Takes the quote.
    pub(crate) fn purchase(&self, who: &RetailPrincipal, new: NewBooking, operator: Option<&str>) -> Result<Purchase> {
        require(who, Permission::Book)?;
        if !matches!(&*new.payment_method, "" | CREDIT) {
            let message = "credit is the only payment method available";
            return Err(invalid("payment_method", message));
        }
        require(who, Permission::PayWithCredit)?;
        let guest = new.guest.checked()?;
        let requests = special_requests(&new.special_requests)?;
        let owner = quoted_by(who, operator);
        let taken = self
            .quotes
            .take(&new.quote_id, &owner, (self.clock)(), |_| Ok::<_, ApiError>(()));
        let Some(Ok(quote)) = taken else {
            let message = "this quote has expired or was already used; quote the rate again";
            return Err(refused(ApiError::not_found(message)));
        };

        Ok(Purchase {
            quote,
            guest,
            requests,
            card: None,
            replaces: None,
            is_change: false,
            operator: operator.map(str::to_owned),
        })
    }

    /// Writes the pending booking and charges the chain for it, or nothing at all.
    pub(crate) async fn reserve(&self, who: &RetailPrincipal, purchase: &Purchase) -> Result<i64> {
        let Purchase {
            quote,
            guest,
            requests,
            card,
            replaces,
            ..
        } = purchase;
        let page = &quote.page;
        let levels = self.credits(&quote.levels, &page.currency).await?;
        let mut chain: Vec<Charge> = levels.into_iter().map(|LevelCredit { charge, .. }| charge).collect();
        if let Some(card) = card {
            for charge in &mut chain {
                charge.card_credit = self.card_credit(card.charge.amount, &page.currency, &charge.credit_currency)?;
            }
        }
        let held = chain.iter().map(|charge| credit::Charge {
            agency: charge.agency_id,
            amount: charge.credit_amount,
            currency: charge.credit_currency.clone(),
        });
        let held: Vec<credit::Charge> = held.collect();
        let booking = NewRetailBooking {
            agency_id: who.user.agency_id,
            user_id: who.user.id,
            property_id: &quote.property_id,
            hotel_name: &page.hotel_name,
            room_name: &page.room_name,
            board_type: page.board_type.as_str(),
            board_name: &page.board_name,
            checkin: page.checkin,
            checkout: page.checkout,
            nights: page.nights,
            adults: page.adults,
            rooms: &page.rooms,
            guest_first_name: &guest.first_name,
            guest_last_name: &guest.last_name,
            guest_email: &guest.email,
            guest_phone: &guest.phone,
            special_requests: requests,
            currency: &page.currency,
            net_total: page.price.net_total,
            sale_total: page.price.total,
            markup_percent: page.markup_percent,
            chain: &chain,
            supplier_total: quote.supplier_total,
            supplier_currency: &quote.supplier_currency,
            refundability: page.refundability.as_str(),
            agency_deadline: page.cancel_deadline,
            supplier_deadline: quote.supplier_deadline,
            buffer_hours: quote.cancel_buffer.as_hours(),
            card: card.as_ref().map(|card| CardPayment {
                id: &card.payment_id,
                amount: card.charge.amount,
                commission_mode: card.charge.mode,
                commission: card.charge.commission,
            }),
            replaces: *replaces,
        };
        let paid_by = if card.is_some() { PaidBy::Card } else { PaidBy::Credit };
        let actor = purchase.actor(who);
        for _ in 0..TRIES {
            let reserved = db::transaction(async |tx| {
                if let Err(refusal) = hold_chain(tx, &held, paid_by).await? {
                    return Ok(Err(refusal));
                }
                let id = retail_bookings::reserve(tx, &booking, &actor).await?;
                if let Some(operator) = &purchase.operator {
                    operator_actions::record_booking(tx, id, operator).await?;
                }
                Ok(Ok(id))
            });
            match reserved.await? {
                Ok(id) => return Ok(id),
                Err(Refusal::LinkMoved) => {}
                Err(Refusal::CreditExceeded { agency, available }) => {
                    let charge = chain.iter().find(|charge| charge.agency_id == agency);
                    let charge = charge.expect("a level of this chain was refused");
                    if purchase.operator.is_none() {
                        return Err(refused(too_little_credit(who, charge, available)));
                    }
                    let path = retail_agencies::chain(who.user.agency_id).await?;
                    let name = name_in(&path, agency);
                    return Err(refused(too_little_credit_of(&name, who, charge, available)));
                }
                Err(refusal) => {
                    return Err(Error::msg(format!("a chain cannot be charged: {refusal:?}")));
                }
            }
        }
        let message = "the client that shares the limit of a root agency kept changing";
        Err(Error::msg(message))
    }

    /// What a card payment pays at a level with this currency.
    fn card_credit(&self, amount: f64, currency: &str, own: &str) -> Result<f64> {
        if own.eq_ignore_ascii_case(currency) {
            return Ok(round2(amount));
        }
        let credit = self.bookings.convert(amount, currency, own);
        credit.map(round2).ok_or_else(|| {
            let message = format!("the payment cannot be recorded in {own} right now; the cards were released");
            refused(ApiError::new(Code::RuleViolation, message))
        })
    }

    /// Has a reserved booking made and writes down what came of it. `Err` is the refusal, once the money was given
    /// back.
    pub(crate) async fn carry_out(
        &self,
        who: &RetailPrincipal,
        recorder: Option<Recorder>,
        id: i64,
        purchase: Purchase,
    ) -> Result<()> {
        let buyer = Buyer::agency(who.commerce_tenant(), recorder);
        let actor = purchase.actor(who);
        let request = purchase.quote.request(id, purchase.guest, purchase.requests);
        let created = self.bookings.create(&buyer, request).await;
        let payment_id = purchase.card.as_ref().map(|card| &*card.payment_id);
        self.finish(id, payment_id, &buyer, created, &actor, purchase.is_change)
            .await?;
        watch_credit(id);
        Ok(())
    }

    async fn finish(
        &self,
        id: i64,
        payment_id: Option<&str>,
        buyer: &Buyer,
        created: Result<Created, ApiError>,
        actor: &str,
        is_change: bool,
    ) -> Result<()> {
        let refusal = match created {
            Ok(Created { booking, .. }) => {
                self.booked(id, payment_id, &booking.itinerary_id, &booking.status, is_change)
                    .await;
                return Ok(());
            }
            Err(refusal) => refusal,
        };
        // An error is not taken at its word: the supplier may have booked before it came to that.
        let found = match self.create_of(id, &buyer.tenant).await {
            Ok(found) => found,
            Err(error) => {
                tracing::error!(%error, id, %refusal, "a create failed and nobody knows what came of it; it stays reserved");
                return Ok(());
            }
        };
        match found {
            None => {
                self.not_booked(id, payment_id, &refusal.message, actor).await;
                Err(refused(refusal))
            }
            Some(platform) if matches!(&*platform.status, "CONFIRMED" | "PENDING") => {
                tracing::warn!(id, itinerary_id = platform.itinerary_id, %refusal, "a create failed after it was booked");
                self.booked(id, payment_id, &platform.itinerary_id, &platform.status, is_change)
                    .await;
                Ok(())
            }
            Some(platform) => {
                self.follow(id, &platform.itinerary_id).await;
                Ok(())
            }
        }
    }
}

/// What the guest wishes for, without the spaces around it.
pub(crate) fn special_requests(requests: &str) -> Result<String> {
    if requests.len() > MAX_REQUESTS {
        let message = "special requests are limited to 1000 characters";
        return Err(invalid("special_requests", message));
    }
    Ok(requests.trim().to_owned())
}

impl LeadGuest {
    pub(crate) fn checked(self) -> Result<Self> {
        let name = |field: &str, label: &str, name: &str| {
            let name = name.trim();
            if name.is_empty() || name.len() > MAX_GUEST_NAME {
                return Err(invalid(field, format!("the guest's {label} name is required")));
            }
            Ok(name.to_owned())
        };
        let guest = Self {
            first_name: name("guest.first_name", "first", &self.first_name)?,
            last_name: name("guest.last_name", "last", &self.last_name)?,
            email: email("guest.email", &self.email)?,
            phone: self.phone.trim().to_owned(),
        };
        if guest.phone.len() > MAX_PHONE {
            return Err(invalid("guest.phone", "the phone number is too long"));
        }
        Ok(guest)
    }
}

impl Kept {
    /// The hold knows the stay and the rooms, so this names only the hold and the guest. The reference leads from the
    /// platform's booking to ours.
    fn request(&self, id: i64, guest: LeadGuest, requests: String) -> CreateRequest {
        CreateRequest {
            hold_token: self.token.clone(),
            guest: Guest {
                first_name: guest.first_name,
                last_name: guest.last_name,
                email: guest.email,
                phone: guest.phone,
                ..Default::default()
            },
            special_instructions: requests,
            client_reference: reference_of(id),
            most: self.most,
            ..Default::default()
        }
    }
}

/// An operator learns all of it: they can talk to whoever has too little.
fn too_little_credit_of(name: &str, who: &RetailPrincipal, charge: &Charge, available: f64) -> ApiError {
    let Charge {
        agency_id,
        credit_amount: needed,
        credit_currency: currency,
        ..
    } = charge;
    let message = format!(
        "the credit of {name} is not enough for this booking: {needed:.2} {currency} needed, {available:.2} available"
    );
    let is_own = *agency_id == who.user.agency_id;
    ApiError::new(Code::RuleViolation, message)
        .with_detail("scope", if is_own { &"own" } else { &"upstream" })
        .with_detail("agency_id", agency_id)
        .with_detail("agency_name", &name)
        .with_detail("available", &available)
        .with_detail("needed", needed)
        .with_detail("currency", currency)
}

/// Of an agency above, the agent learns that it has too little and not how much.
fn too_little_credit(who: &RetailPrincipal, charge: &Charge, available: f64) -> ApiError {
    if charge.agency_id != who.user.agency_id {
        let message = "the credit of an agency above yours is not enough for this booking; contact your parent agency";
        return ApiError::new(Code::RuleViolation, message).with_detail("scope", &"upstream");
    }
    let message = "your agency's credit is not enough for this booking";
    ApiError::new(Code::RuleViolation, message)
        .with_detail("scope", &"own")
        .with_detail("available", &available)
        .with_detail("needed", &charge.credit_amount)
        .with_detail("currency", &charge.credit_currency)
}
