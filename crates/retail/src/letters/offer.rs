//! The letter that brings a customer an offer.
//!
//! It comes from the agency: its name stands at the top, and a reply goes to the agent who sent it. The prices are only
//! in the document it brings.

use abeds_auth::retail::RetailPrincipal;
use abeds_booking::post::{self, later};
use abeds_db::Result;
use abeds_db::retail_notifications::Letter;
use abeds_db::retail_offers::{self, Line, Offer};
use abeds_foundation::error::ApiError;
use laravel::container::Inject;
use laravel::lang;
use laravel::mail::{Attachment, Message};
use laravel::queue::{Queueable, job};
use laravel::view::{data, view};
use serde::Deserialize;

use super::deliver;
use crate::documents::agency_of;
use crate::input::{email, invalid, language};
use crate::offers::{reach_to_edit, title_of};
use crate::wording::{day, joined, language_of, no_promise, spoken_by};
use crate::{RetailService, refused};

/// Counted in letters.
const MAX_MESSAGE: usize = 1000;

/// To whom an offer goes.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct OfferDelivery {
    pub email: String,
    /// Empty for the agency's.
    pub lang: String,
    /// What the agent has to say to the customer.
    pub message: String,
}

#[derive(Queueable)]
struct OfferLetter {
    offer_id: i64,
    to: String,
    reply_to: String,
    language: String,
    message: String,
}

impl RetailService {
    /// Sends an offer to a customer. It is made and sent later, and
    /// [`letters_with_offer`](Self::letters_with_offer) tells what became of it.
    pub async fn send_offer(&self, who: &RetailPrincipal, id: i64, delivery: OfferDelivery) -> Result<()> {
        let offer = reach_to_edit(who, id).await?;
        let to = email("email", &delivery.email)?;
        if !delivery.lang.is_empty() {
            language("lang", delivery.lang.clone())?;
        }
        if delivery.message.chars().count() > MAX_MESSAGE {
            return Err(invalid("message", "message is too long"));
        }
        if offer.line_count == 0 {
            let message = "add at least one room to the quotation before sending it";
            return Err(refused(ApiError::conflict(message)));
        }
        let agency = agency_of(offer.agency_id).await;
        let letter = OfferLetter {
            offer_id: id,
            to,
            reply_to: who.user.email.clone(),
            language: language_of(&delivery.lang, spoken_by(agency.as_ref()), "en"),
            message: delivery.message.trim().to_owned(),
        };
        later(async move { letter.dispatch().await.map(drop) });
        Ok(())
    }
}

#[job(
    name = "retail.offer-letter",
    tries = 3,
    backoff = [1.minutes(), 10.minutes()],
    timeout = 3.minutes()
)]
impl OfferLetter {
    async fn handle(self, retail: Inject<RetailService>) -> Result<()> {
        let Some(offer) = retail_offers::find(self.offer_id).await? else {
            return Ok(());
        };
        let lines = retail_offers::lines(offer.id).await?;
        lang::set_locale(&*self.language);
        let mut message = self.text(&offer, &lines);
        if post::leaves() {
            let document = retail.document_of(&offer, &lines, self.language.clone()).await;
            let filename = document.filename.clone();
            // Without the document the letter is worth nothing.
            message = message.attach(Attachment::from_bytes(document.to_pdf().await?, filename));
        }
        let letter = Letter {
            agency_id: offer.agency_id,
            booking_id: None,
            offer_id: Some(offer.id),
            kind: "offer_sent",
            language: &self.language,
            recipients: &[self.to],
        };
        if deliver(letter, message).await? {
            retail_offers::mark_sent(offer.id).await?;
        }
        Ok(())
    }
}

impl OfferLetter {
    fn text(&self, offer: &Offer, lines: &[Line]) -> Message {
        let agency = &offer.agency_name;
        let intro = lang::get!("Please find our quotation attached.");
        let hotels = hotels_of(lines);
        let agent = joined(" · ", [&**agency, &offer.user_name]);
        let sender = format!("{}: {agent}", lang::get!("Prepared by"));
        let footer = no_promise();

        let mut paragraphs = vec![intro.clone()];
        if !self.message.is_empty() {
            paragraphs.push(self.message.clone());
        }
        let list: Vec<String> = hotels.iter().map(|hotel| format!("- {hotel}")).collect();
        paragraphs.extend([list.join("\n"), sender.clone(), footer.clone()]);
        let message = &self.message;
        Message::new()
            .reply_to(&*self.reply_to)
            .subject(lang::get!("Your quotation: :title", title = title_of(offer)))
            .text(format!("{}\n", paragraphs.join("\n\n")))
            .html(view(
                "retail::offer",
                data! { agency, intro, message, hotels, sender, footer },
            ))
            .tag("category", "retail-offer-sent")
    }
}

/// Every hotel once, with the days of its first room.
fn hotels_of(lines: &[Line]) -> Vec<String> {
    let is_first = |(at, line): &(usize, &Line)| {
        let before = &lines[..*at];
        !before.iter().any(|other| other.property_id == line.property_id)
    };
    let text = |(_, line): (usize, &Line)| {
        let (from, to) = (day(line.checkin), day(line.checkout));
        format!("{} ({from} – {to})", line.hotel_name)
    };
    lines.iter().enumerate().filter(is_first).map(text).collect()
}
