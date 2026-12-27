//! The price of what an agent wants to book, confirmed by its supplier and kept for one booking.
//!
//! ```text
//! offers of a search -> Selection         one hotel, one supplier, a rate for every room
//!                    -> platform quote    the supplier confirms the price
//!                    -> QuotePage         the same in the agency's prices and terms, with its credit
//!                    -> Kept              what the booking needs and the agent must not see
//! ```
//!
//! The agency pays the price it was shown. When the supplier's has risen since the search we earn less, and only when
//! it is above what the root agency pays us there is no quote. The same limit holds once more when it is booked.

mod selection;

use std::sync::Arc;

use abeds_auth::retail::{Permission, RetailPrincipal};
use abeds_booking::{Buyer, Quote, QuoteRequest, Sold, schedule};
use abeds_db::Result;
use abeds_db::booking_room::TermsLink;
use abeds_db::credit::{self, AgencyCredit};
use abeds_db::retail_bookings::{Charge, Room};
use abeds_foundation::error::{ApiError, Code};
use abeds_foundation::json::{parse_rfc3339, to_raw};
use abeds_search::offer::{Board, Confirmation, Refundability};
use abeds_search::round2;
use abeds_sessionlog::Recorder;
use jiff::civil::Date;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use self::selection::Selection;
use crate::payments::CardCharge;
use crate::pricing::{LevelPrice, Price};
use crate::search::{HotelPolicies, Occupancy, Run, View};
use crate::taxes::{Priced, lines_in, taxes};
use crate::terms::{AgencyTerms, CancelStep, Label, buffer_of};
use crate::{RetailService, no_such, reach, refused, require};

/// Absorbs the double arithmetic of amounts that have two decimals in the database.
const TOLERANCE: f64 = 0.005;

/// One rate for the whole party in `offer_id`, or one for each requested room in `offer_ids`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct NewQuote {
    pub search_id: String,
    pub offer_id: String,
    pub offer_ids: Vec<String>,
}

/// What the agent sees before booking. The names of a room and its board are those of the first room.
#[derive(Debug, Serialize)]
pub struct QuotePage {
    pub quote_id: String,
    pub expires_at: Timestamp,
    /// Our own hotel, under the name its supplier gives it.
    pub property_id: String,
    pub hotel_name: String,
    pub room_name: String,
    pub board_type: Board,
    pub board_name: String,
    pub checkin: Date,
    pub checkout: Date,
    pub nights: u32,
    pub adults: i64,
    pub rooms: Vec<Room>,
    pub currency: String,
    pub markup_percent: f64,
    /// In the agency's terms, as are the deadline and the schedule.
    pub refundability: Refundability,
    pub cancel_deadline: Option<Timestamp>,
    pub deadline_known: bool,
    pub confirmation: Confirmation,
    pub cancel_schedule: Vec<CancelStep>,
    /// What the hotel wants the guest to know.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub remarks: Vec<String>,
    /// Must be shown next to the button that books. Their addresses name the supplier, which nothing else does.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub terms_links: Vec<TermsLink>,
    /// The bed the guest asks for. The hotel promises none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub bed_type: String,
    /// Exchange rates move between the search and the quote.
    pub price_changed: bool,
    pub shown_total: f64,
    #[serde(flatten)]
    pub price: Price,
    pub credit: CreditCheck,
    /// When the agency gets its own markup of a card payment.
    pub card_commission_mode: &'static str,
    /// What a card would be charged.
    pub card_charge: f64,
    pub card_markup: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub taxes: Option<Box<RawValue>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hotel_policies: Option<HotelPolicies>,
}

/// Whether the booking can be paid on credit. Of the agencies above, an agent learns only that one of them has too
/// little left.
#[derive(Debug, Serialize)]
pub struct CreditCheck {
    pub currency: String,
    pub available: f64,
    pub needed: f64,
    pub sufficient: bool,
    pub upstream_blocked: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unlimited: bool,
}

/// A quote that can be booked.
pub(crate) struct Kept {
    pub page: Arc<QuotePage>,
    /// Books it at the platform.
    pub token: String,
    /// The supplier's own property, or our hotel when it has none.
    pub property_id: String,
    pub supplier_total: f64,
    pub supplier_currency: String,
    pub supplier_deadline: Option<Timestamp>,
    pub cancel_buffer: SignedDuration,
    /// What every level pays, the root first.
    pub levels: Vec<LevelPrice>,
    /// The most the supplier may charge by the time it is booked, in its own currency.
    pub most: Option<f64>,
}

/// What a booking charges one level, and what that level can spend.
pub(crate) struct LevelCredit {
    pub charge: Charge,
    pub credit: AgencyCredit,
}

impl LevelCredit {
    pub fn is_enough(&self) -> bool {
        self.credit.unlimited || self.charge.credit_amount <= self.credit.available + TOLERANCE
    }
}

/// A quote that was just made, for whoever asked for it.
pub(crate) struct Quoted {
    pub page: Arc<QuotePage>,
    pub supplier_total: f64,
    pub supplier_currency: String,
    pub credits: Vec<LevelCredit>,
}

/// Under whose name a quote is kept. One that an operator made is none of the user whose booking it will be.
pub(crate) fn quoted_by(who: &RetailPrincipal, operator: Option<&str>) -> String {
    let user = who.user.id;
    operator.map_or_else(|| user.to_string(), |operator| format!("{user} {operator}"))
}

impl RetailService {
    pub async fn quote(
        &self,
        who: &RetailPrincipal,
        recorder: Option<Recorder>,
        asked: NewQuote,
    ) -> Result<Arc<QuotePage>> {
        let offer_ids = asked.offers().map_err(refused)?;
        require(who, Permission::Book)?;
        let now = (self.clock)();
        let run = self.searches.of_user(&asked.search_id, who.user.id, now);
        let run = run.ok_or_else(|| refused(ApiError::not_found("this search has expired; search again")))?;
        Ok(self.quote_run(who, recorder, &run, &offer_ids, None).await?.page)
    }

    /// Quotes rates of a search for the agency of `who`. `operator` is set when one of our own staff asks.
    pub(crate) async fn quote_run(
        &self,
        who: &RetailPrincipal,
        recorder: Option<Recorder>,
        run: &Run,
        offer_ids: &[String],
        operator: Option<&str>,
    ) -> Result<Quoted> {
        let now = (self.clock)();
        let selection = Selection::of(run, offer_ids).map_err(refused)?;
        let lead = selection.lead();
        let view = &run.view;
        let currency = &view.currency;
        let (nights, markup_percent) = (view.nights, view.wishes.markup_percent);

        // The hotel as this supplier sells it. Our own hotel can have the name of another supplier's property, and
        // when the two were matched wrongly the guest must not get that one.
        let content = match &*lead.property_id {
            "" => None,
            id => abeds_content::property(id, &self.search.amenities(), None).await.ok(),
        };
        let quote = self.confirmed(who, recorder, view, &selection, offer_ids).await?;

        let totals = totals_of(&quote, offer_ids).into_iter();
        let totals = totals.map(|total| self.bookings.convert(total, &quote.currency, currency));
        let totals: Vec<f64> = totals.collect::<Option<_>>().ok_or_else(|| {
            let message = format!("this rate cannot be priced in {currency} right now; try again later");
            refused(ApiError::new(Code::RuleViolation, message))
        })?;
        let price = view.chain.price_together(&totals, nights, markup_percent);
        let terms = self.terms_of(view, &quote, &selection, &price, now);
        let taxes = self.taxes_of(&quote, &lead.supplier_code, currency, &price)?;

        let levels = view.chain.levels(&totals, nights);
        let credits = self.credits(&levels, currency).await?;
        let agency = reach(who, who.user.agency_id).await?;
        let card = CardCharge::of(&agency.card_commission_mode, &price);
        let shown_total = selection.rates.iter().fold(0.0, |sum, rate| sum + rate.shown_total);
        let name = content.as_ref().map(|content| &content.summary.name);
        let name = name.filter(|name| !name.trim().is_empty()).unwrap_or(&lead.hotel_name);
        let page = Arc::new(QuotePage {
            quote_id: format!("rq_{}", hex::encode(rand::random::<[u8; 16]>())),
            expires_at: quote.expires_at,
            property_id: lead.hotel_id.clone(),
            hotel_name: name.clone(),
            room_name: lead.room_name.clone(),
            board_type: lead.board,
            board_name: lead.board_name.clone(),
            checkin: view.checkin,
            checkout: view.checkout,
            nights,
            adults: adults_of(&view.party),
            rooms: selection.rooms(view, &totals),
            currency: currency.clone(),
            markup_percent,
            refundability: terms.label.refundability,
            cancel_deadline: terms.label.deadline,
            deadline_known: terms.label.is_deadline_known,
            confirmation: quote.confirmation,
            cancel_schedule: terms.schedule,
            remarks: not_blank(&quote.remarks),
            terms_links: quote.terms_links,
            bed_type: quote.bed_type,
            price_changed: price.total != shown_total,
            shown_total,
            price,
            credit: CreditCheck::of(&credits),
            card_commission_mode: card.mode,
            card_charge: card.amount,
            card_markup: round2(price.total - price.net_total),
            taxes,
            hotel_policies: content.as_ref().map(HotelPolicies::of),
        });
        let kept = Kept {
            page: page.clone(),
            token: quote.token,
            property_id: match &*lead.property_id {
                "" => lead.hotel_id.clone(),
                id => id.to_owned(),
            },
            supplier_total: quote.total,
            most: self.most(view, &totals, &quote.currency),
            supplier_currency: quote.currency,
            supplier_deadline: terms.supplier_deadline,
            cancel_buffer: view.cancel_buffer,
            levels,
        };
        let quoted = Quoted {
            page: page.clone(),
            supplier_total: kept.supplier_total,
            supplier_currency: kept.supplier_currency.clone(),
            credits,
        };
        let owner = quoted_by(who, operator);
        self.quotes
            .keep(page.quote_id.clone(), &owner, page.expires_at, kept, now);
        Ok(quoted)
    }

    /// Has the supplier confirm the price, up to what the root agency pays us.
    async fn confirmed(
        &self,
        who: &RetailPrincipal,
        recorder: Option<Recorder>,
        view: &View,
        selection: &Selection,
        offer_ids: &[String],
    ) -> Result<Quote> {
        let ceiling = |searched: &[f64], from: &str| {
            let totals = searched
                .iter()
                .map(|total| self.bookings.convert(*total, from, &view.currency));
            self.most(view, &totals.collect::<Option<Vec<f64>>>()?, from)
        };
        let buyer = Buyer::agency(who.commerce_tenant(), recorder);
        let request = selection.request(view, offer_ids, who.language());
        let quote = self.bookings.quote_within(&buyer, request, Some(&ceiling)).await;
        quote.map_err(refused)
    }

    fn terms_of(&self, view: &View, quote: &Quote, selection: &Selection, price: &Price, now: Timestamp) -> Terms {
        let supplier = SupplierTerms::of(quote, selection);
        let sold = Sold {
            rooms: &quote.rooms,
            total: quote.total,
            currency: &quote.currency,
            checkin: view.checkin,
            checkout: view.checkout,
            refundable: quote.refundable,
        };
        let steps = schedule(sold, now, &|amount, from, to| self.bookings.convert(amount, from, to));
        let terms = AgencyTerms {
            steps: &steps,
            buffer: view.cancel_buffer,
        };
        let label = terms.label(supplier.refundability, supplier.deadline, now);
        let terms = AgencyTerms {
            buffer: buffer_of(view.cancel_buffer, label.deadline, supplier.deadline),
            ..terms
        };
        Terms {
            schedule: terms.schedule(label.refundability, price.net_total, price.total, now),
            label,
            supplier_deadline: supplier.deadline,
        }
    }

    /// The taxes in the agency's currency. `None` when the supplier names none.
    fn taxes_of(
        &self,
        quote: &Quote,
        supplier_code: &str,
        currency: &str,
        price: &Price,
    ) -> Result<Option<Box<RawValue>>> {
        let setup = self.search.setup();
        let lines = lines_in(currency, &quote.tax_lines, &quote.currency, |amount, from, to| {
            self.bookings.convert(amount, from, to)
        });
        let priced = Priced {
            supplier_code,
            labels: &setup.tax_labels,
            currency,
            sale: price.total,
            net: price.net_total,
        };
        Ok(taxes(&lines, priced).map(|taxes| to_raw(&taxes)).transpose()?)
    }

    /// The most a supplier may charge for rates of these totals: what the root agency pays us for them. `None` without
    /// an exchange rate.
    fn most(&self, view: &View, totals: &[f64], supplier_currency: &str) -> Option<f64> {
        let sale = view.chain.levels(totals, view.nights).first()?.net_total;
        let most = self.bookings.convert(sale, &view.currency, supplier_currency)?;
        // Down to the cent: a conversion must not lift it above what we are paid.
        Some((most * 100.0).floor() / 100.0)
    }

    /// What a booking charges every level in its own credit currency, and what each has left.
    pub(crate) async fn credits(&self, levels: &[LevelPrice], currency: &str) -> Result<Vec<LevelCredit>> {
        let mut credits = Vec::with_capacity(levels.len());
        for level in levels {
            let credit = credit::of_agency(level.agency_id).await?;
            let credit = credit.ok_or_else(|| no_such("agency"))?;
            let own = &credit.credit_currency;
            let amount = if own.eq_ignore_ascii_case(currency) {
                level.net_total
            } else {
                let amount = self.bookings.convert(level.net_total, currency, own);
                round2(amount.ok_or_else(|| {
                    let message = format!("credit in {own} cannot be checked right now; try again later");
                    refused(ApiError::new(Code::RuleViolation, message))
                })?)
            };
            let charge = Charge {
                agency_id: level.agency_id,
                percent: level.percent,
                net_total: level.net_total,
                credit_currency: own.clone(),
                credit_amount: amount,
                card_credit: 0.0,
            };
            credits.push(LevelCredit { charge, credit });
        }
        Ok(credits)
    }
}

impl NewQuote {
    fn offers(&self) -> Result<Vec<String>, ApiError> {
        match (&*self.offer_id, &*self.offer_ids) {
            ("", ids) => Ok(ids.to_vec()),
            (id, []) => Ok(vec![id.to_owned()]),
            _ => Err(ApiError::invalid("send offer_id or offer_ids, not both").with_field("offer_ids")),
        }
    }
}

impl Selection {
    /// Names the rates to the platform. A single one comes with its stay, which the platform compares with the offer.
    fn request(&self, view: &View, offer_ids: &[String], language: &str) -> QuoteRequest {
        let common = QuoteRequest {
            currency: view.currency.clone(),
            language: language.to_owned(),
            ..Default::default()
        };
        let [offer_id] = offer_ids else {
            return QuoteRequest {
                rate_ids: offer_ids.to_vec(),
                ..common
            };
        };
        let rate = self.lead();
        let party = match rate.room {
            Some(room) => &view.party[room..=room],
            None => &view.party,
        };
        QuoteRequest {
            offer_id: offer_id.clone(),
            property_id: rate.hotel_id.clone(),
            room_id: rate.room_id.clone(),
            rate_id: rate.rate_id.clone(),
            checkin: view.checkin.to_string(),
            checkout: view.checkout.to_string(),
            occupancy: adults_of(party),
            ..common
        }
    }

    /// The requested rooms with what each of them costs.
    fn rooms(&self, view: &View, totals: &[f64]) -> Vec<Room> {
        let rooms = view.party.iter().enumerate().map(|(index, room)| {
            let (place, rate) = self.of_room(index);
            // Rates that the supplier prices only together have no price of their own.
            let has_price = rate.room.is_some() && totals.len() == self.rates.len();
            let price = has_price.then(|| {
                let markup_percent = view.wishes.markup_percent;
                view.chain.price(totals[place], view.nights, markup_percent)
            });
            Room {
                room_index: index as i64,
                room_name: rate.room_name.clone(),
                board_type: rate.board.as_str().to_owned(),
                board_name: rate.board_name.clone(),
                adults: room.adults,
                children_ages: room.children_ages.clone(),
                net_total: price.map_or(0.0, |price| price.net_total),
                sale_total: price.map_or(0.0, |price| price.total),
                ..Default::default()
            }
        });
        rooms.collect()
    }
}

/// What the agency gets back of a quote.
struct Terms {
    label: Label,
    schedule: Vec<CancelStep>,
    /// Without our buffer.
    supplier_deadline: Option<Timestamp>,
}

/// What the supplier gives back, before our buffer.
#[derive(Clone, Copy)]
struct SupplierTerms {
    refundability: Refundability,
    /// `None` too when nothing is given back.
    deadline: Option<Timestamp>,
}

impl SupplierTerms {
    fn of(quote: &Quote, selection: &Selection) -> Self {
        let rates = || selection.rates.iter();
        let say = |wanted: Refundability| quote.rooms.iter().any(|room| room.refundability == wanted.as_str());
        let was_partial = rates().any(|rate| rate.refundability == Refundability::PartiallyRefundable);
        // Expedia says "not refundable" of a rate of which some nights never are.
        let is_partial_after_all = !quote.refundable
            && (was_partial || say(Refundability::PartiallyRefundable))
            && !say(Refundability::NonRefundable);
        if !quote.refundable && !is_partial_after_all {
            return Self {
                refundability: Refundability::NonRefundable,
                deadline: None,
            };
        }
        // Some suppliers tell their terms only for a quote.
        let deadline = rates().filter_map(|rate| rate.deadline).min();
        Self {
            refundability: if was_partial || is_partial_after_all {
                Refundability::PartiallyRefundable
            } else {
                Refundability::Refundable
            },
            deadline: deadline.or_else(|| parse_rfc3339(&quote.cancel_deadline)),
        }
    }
}

impl CreditCheck {
    /// The last level is the agency itself.
    fn of(credits: &[LevelCredit]) -> Self {
        let (own, above) = credits.split_last().expect("a chain ends with its agency");
        Self {
            currency: own.credit.credit_currency.clone(),
            available: own.credit.available,
            needed: own.charge.credit_amount,
            sufficient: own.is_enough(),
            upstream_blocked: !above.iter().all(LevelCredit::is_enough),
            unlimited: own.credit.unlimited,
        }
    }
}

/// The supplier's total of each rate, or one for all of them when the supplier prices the rooms only together.
fn totals_of(quote: &Quote, offer_ids: &[String]) -> Vec<f64> {
    if offer_ids.len() == 1 {
        return vec![quote.total];
    }
    let total = |id: &String| {
        let rooms = quote.rooms.iter().filter(|room| room.rate_id == *id);
        rooms.fold(0.0, |sum, room| sum + round2(room.total_amount))
    };
    let totals: Vec<f64> = offer_ids.iter().map(total).collect();
    if totals.iter().all(|total| *total > 0.0) {
        totals
    } else {
        vec![quote.total]
    }
}

fn adults_of(party: &[Occupancy]) -> i64 {
    party.iter().map(|room| room.adults).sum()
}

pub(crate) fn not_blank(texts: &[String]) -> Vec<String> {
    let texts = texts.iter().map(|text| text.trim());
    texts.filter(|text| !text.is_empty()).map(str::to_owned).collect()
}
