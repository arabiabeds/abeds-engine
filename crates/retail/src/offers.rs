//! Offers: what an agent hands to a customer before anything is booked. The site calls one a quotation.
//!
//! ```text
//! rates of a search ──> lines, each as the search showed it ──> the agent's commission and markup on each
//!                                                                 └─> a PDF, or an e-mail with it: src/letters
//! ```
//!
//! An offer holds no room and no price. It is never booked from: the agent searches again, and pays what a
//! [quote](crate::quote) says then.
//!
//! Whoever may search may make offers. An agent sees their own, and somebody who sees every booking sees all of the
//! agency and of those below it. Changing or sending one is left to who made it and to the agency's own staff who see
//! everything: the agency above did not make that promise to the customer.

mod photos;

use abeds_auth::retail::{Permission, RetailPrincipal};
use abeds_db::Result;
use abeds_db::retail_notifications::{self, Notification};
use abeds_db::retail_offers::{self, AMOUNT, Line, NewLine, Offer, PERCENT, Terms};
use abeds_foundation::error::ApiError;
use abeds_foundation::json::{parse_rfc3339, to_raw};
use abeds_search::{answer, round2};
use laravel::{db, lang};
use serde::{Deserialize, Serialize};

pub(crate) use self::photos::Photos;
use crate::documents::{Document, OfferPaper, agency_of, logo_of};
use crate::input::{invalid, language};
use crate::search::{Sale, View};
use crate::wording::{joined, language_of, spoken_by};
use crate::{RetailService, no_such, reach_of, refused, require};

const MAX_LINES: i64 = 100;
/// How many rates can be added at once.
const MAX_RATES: usize = 20;
// Counted in letters.
const MAX_TITLE: usize = 200;
const MAX_NOTES: usize = 2000;
/// In percent, of a commission and of a markup.
const MAX_PERCENT: f64 = 1000.0;
const MAX_AMOUNT: f64 = 1e9;

#[derive(Debug, Serialize)]
pub struct OfferPage {
    #[serde(flatten)]
    pub offer: Offer,
    /// `None` in a list.
    pub lines: Option<Vec<Line>>,
    pub can_edit: bool,
}

/// What an offer says besides its lines. What is missing stays as it is.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct OfferText {
    pub title: Option<String>,
    pub customer_name: Option<String>,
    pub notes: Option<String>,
}

/// Rates of a search that can still be read. `offer_ids` are the search's names for them and no offers of ours.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct NewLines {
    pub search_id: String,
    pub offer_ids: Vec<String>,
}

/// What an agent puts on top of a line. What is missing stays as it is.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct LineTerms {
    pub commission_percent: Option<f64>,
    pub markup_mode: Option<String>,
    pub markup_value: Option<f64>,
}

impl RetailService {
    /// One page of the offers `who` can see, and how many there are.
    pub async fn offers(
        &self,
        who: &RetailPrincipal,
        text: &str,
        limit: i64,
        offset: i64,
    ) -> Result<(i64, Vec<OfferPage>)> {
        require(who, Permission::Search)?;
        let (total, offers) = retail_offers::page(reach_of(who), text, limit, offset).await?;
        let page = |offer| OfferPage {
            can_edit: can_edit(who, &offer),
            offer,
            lines: None,
        };
        Ok((total, offers.into_iter().map(page).collect()))
    }

    pub async fn offer(&self, who: &RetailPrincipal, id: i64) -> Result<OfferPage> {
        let offer = reach_offer(who, id).await?;
        Ok(OfferPage {
            can_edit: can_edit(who, &offer),
            offer,
            lines: Some(retail_offers::lines(id).await?),
        })
    }

    /// Makes an offer without any lines.
    pub async fn create_offer(&self, who: &RetailPrincipal, text: OfferText) -> Result<OfferPage> {
        require(who, Permission::Search)?;
        let OfferText {
            title,
            customer_name,
            notes,
        } = text.checked()?;
        let [title, customer_name, notes] = [title, customer_name, notes].map(Option::unwrap_or_default);
        let id = retail_offers::create(who.user.agency_id, who.user.id, &title, &customer_name, &notes).await?;
        self.offer(who, id).await
    }

    pub async fn update_offer(&self, who: &RetailPrincipal, id: i64, text: OfferText) -> Result<OfferPage> {
        reach_to_edit(who, id).await?;
        let OfferText {
            title,
            customer_name,
            notes,
        } = text.checked()?;
        retail_offers::update(id, title.as_deref(), customer_name.as_deref(), notes.as_deref()).await?;
        self.offer(who, id).await
    }

    pub async fn delete_offer(&self, who: &RetailPrincipal, id: i64) -> Result<()> {
        reach_to_edit(who, id).await?;
        retail_offers::delete(id).await
    }

    /// Adds rates of one of the agent's own searches, as the search showed them. The agent sends only their ids, so
    /// nobody can put a price into an offer that no supplier has asked for. A rate the offer has already is left out.
    pub async fn add_offer_lines(&self, who: &RetailPrincipal, id: i64, rates: &NewLines) -> Result<OfferPage> {
        reach_to_edit(who, id).await?;
        if !(1..=MAX_RATES).contains(&rates.offer_ids.len()) {
            return Err(invalid("offer_ids", "send between 1 and 20 offer_ids"));
        }
        let run = self
            .searches
            .of_user(&rates.search_id, who.user.id, (self.clock)())
            .ok_or_else(|| refused(ApiError::not_found("this search has expired; search again")))?;
        let lines = run.rates(&rates.offer_ids, |hotel, sale| line_of(&run.view, hotel, sale));
        let lines: Option<Vec<NewLine>> = lines.into_iter().collect();
        let lines = lines.ok_or_else(|| invalid("offer_ids", "an offer_id does not belong to this search"))?;

        let currency = &run.view.currency;
        db::transaction(async |tx| {
            let agreed = retail_offers::lock(tx, id).await?.ok_or_else(|| no_such("offer"))?;
            let mut has_added = false;
            for line in &lines {
                has_added |= retail_offers::add(tx, id, line).await?;
            }
            if !has_added {
                return Ok(());
            }
            if !agreed.is_empty() && agreed != *currency {
                let message = format!("this offer is in another currency; start a new offer for {currency}");
                return Err(refused(ApiError::conflict(message)));
            }
            if retail_offers::have_added(tx, id, currency).await? > MAX_LINES {
                let message = format!("an offer holds at most {MAX_LINES} lines");
                return Err(refused(ApiError::conflict(message)));
            }
            Ok(())
        })
        .await?;
        self.offer(who, id).await
    }

    pub async fn price_offer_line(
        &self,
        who: &RetailPrincipal,
        id: i64,
        line_id: i64,
        terms: LineTerms,
    ) -> Result<OfferPage> {
        reach_to_edit(who, id).await?;
        let lines = retail_offers::lines(id).await?;
        let line = lines.into_iter().find(|line| line.id == line_id);
        let terms = terms.over(line.ok_or_else(no_such_line)?)?;
        if !retail_offers::set_terms(id, line_id, &terms).await? {
            return Err(no_such_line());
        }
        self.offer(who, id).await
    }

    pub async fn delete_offer_line(&self, who: &RetailPrincipal, id: i64, line_id: i64) -> Result<OfferPage> {
        reach_to_edit(who, id).await?;
        if !retail_offers::delete_line(id, line_id).await? {
            return Err(no_such_line());
        }
        self.offer(who, id).await
    }

    /// Takes a hotel out of an offer, with all its rooms.
    pub async fn delete_offer_hotel(&self, who: &RetailPrincipal, id: i64, property_id: &str) -> Result<OfferPage> {
        reach_to_edit(who, id).await?;
        retail_offers::delete_hotel(id, property_id).await?;
        self.offer(who, id).await
    }

    /// The offer as a customer gets it. An empty `wanted` stands for the agency's language.
    pub async fn offer_document(&self, who: &RetailPrincipal, id: i64, wanted: &str) -> Result<Document> {
        let offer = reach_offer(who, id).await?;
        if !wanted.is_empty() {
            language("lang", wanted.to_owned())?;
        }
        let agency = agency_of(offer.agency_id).await;
        let language = language_of(wanted, spoken_by(agency.as_ref()), "en");
        let lines = retail_offers::lines(id).await?;
        Ok(self.document_of(&offer, &lines, language).await)
    }

    pub(crate) async fn document_of(&self, offer: &Offer, lines: &[Line], language: String) -> Document {
        let paper = OfferPaper {
            offer,
            lines,
            agency: agency_of(offer.agency_id).await,
            logo: logo_of(offer.agency_id).await,
            photos: Photos::of(lines).await,
            made_at: (self.clock)(),
        };
        lang::set_locale(&*language);
        Document {
            filename: format!("quotation-{}.pdf", offer.id),
            paper: paper.paper(),
            language,
        }
    }

    /// The e-mails with an offer, the oldest first.
    pub async fn letters_with_offer(&self, who: &RetailPrincipal, id: i64) -> Result<Vec<Notification>> {
        reach_offer(who, id).await?;
        retail_notifications::of_offer(id).await
    }
}

impl OfferText {
    /// Without the spaces around the texts.
    fn checked(self) -> Result<Self> {
        let checked = |field: &str, text: Option<String>, most: usize| {
            let is_too_long = text.as_ref().is_some_and(|text| text.chars().count() > most);
            if is_too_long {
                return Err(invalid(field, format!("{field} is too long")));
            }
            Ok(text.map(|text| text.trim().to_owned()))
        };
        Ok(Self {
            title: checked("title", self.title, MAX_TITLE)?,
            customer_name: checked("customer_name", self.customer_name, MAX_TITLE)?,
            notes: checked("notes", self.notes, MAX_NOTES)?,
        })
    }
}

impl LineTerms {
    /// These terms, with those the line has for what is missing. Only together they say whether a markup is too high.
    fn over(self, line: Line) -> Result<Terms> {
        let terms = Terms {
            commission_percent: self.commission_percent.unwrap_or(line.commission_percent),
            markup_mode: self.markup_mode.unwrap_or(line.markup_mode),
            markup_value: self.markup_value.unwrap_or(line.markup_value),
        };
        if !(0.0..=MAX_PERCENT).contains(&terms.commission_percent) {
            let message = "commission_percent must be between 0 and 1000";
            return Err(invalid("commission_percent", message));
        }
        let (most, message) = match &*terms.markup_mode {
            AMOUNT => (MAX_AMOUNT, "the markup amount must be 0 or more"),
            PERCENT => (MAX_PERCENT, "the markup percent must be between 0 and 1000"),
            _ => return Err(invalid("markup_mode", "markup_mode must be amount or percent")),
        };
        if !(0.0..=most).contains(&terms.markup_value) {
            return Err(invalid("markup_value", message));
        }
        Ok(terms)
    }
}

/// What the agent has on the screen, and what the agency pays for it.
fn line_of(view: &View, hotel: &answer::Hotel, sale: &Sale) -> NewLine {
    let rate = &sale.rate;
    NewLine {
        property_id: hotel.property_id.to_owned(),
        hotel_name: hotel.name.to_owned(),
        hotel_stars: hotel.star_rating,
        hotel_address: joined(", ", [hotel.address, hotel.city]),
        hotel_city: hotel.city.to_owned(),
        country_code: hotel.country_code.to_owned(),
        image_url: hotel.image_url.to_owned(),
        room_name: sale.room_name().to_owned(),
        board_type: rate.board_type.as_str().to_owned(),
        board_name: rate.board_name.to_owned(),
        refundability: rate.refundability.as_str().to_owned(),
        cancel_deadline: parse_rfc3339(&rate.cancel_deadline),
        deadline_known: rate.deadline_known,
        checkin: view.checkin,
        checkout: view.checkout,
        nights: view.nights.into(),
        occupancies: to_raw(&view.party).expect("a party is plain data"),
        room_indexes: rate.room_indexes.clone(),
        currency: view.currency.clone(),
        base_amount: round2(rate.price.net_total),
    }
}

async fn reach_offer(who: &RetailPrincipal, id: i64) -> Result<Offer> {
    require(who, Permission::Search)?;
    let offer = retail_offers::find_within(reach_of(who), id).await?;
    offer.ok_or_else(|| no_such("offer"))
}

/// An offer that `who` may only read is not there for a change.
pub(crate) async fn reach_to_edit(who: &RetailPrincipal, id: i64) -> Result<Offer> {
    let offer = reach_offer(who, id).await?;
    if can_edit(who, &offer) {
        Ok(offer)
    } else {
        Err(no_such("offer"))
    }
}

/// For an offer that `who` can see.
fn can_edit(who: &RetailPrincipal, offer: &Offer) -> bool {
    offer.user_id == who.user.id || (offer.agency_id == who.user.agency_id && who.can(Permission::ViewAllBookings))
}

/// What a customer reads at the top of an offer, in the language that is set.
pub(crate) fn title_of(offer: &Offer) -> String {
    match offer.title.trim() {
        "" => lang::get!("Quotation"),
        title => title.to_owned(),
    }
}

fn no_such_line() -> laravel::Error {
    no_such("offer line")
}
