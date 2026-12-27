//! What an agency is told by e-mail: what became of a booking, and that its credit runs low.
//!
//! ```text
//! something is written down ──> a job, in the background
//!                                 └─> reads the booking again, writes the letter in the agency's language, sends it,
//!                                     and notes in own_portal.retail_notifications what became of it
//! ```
//!
//! An e-mail never stops what it is about, and nobody waits for one. The jobs are those of the framework's queue. The
//! `sync` connection, which needs no table, runs them in this process: a letter that was not sent when the process ends
//! is lost. A connection that keeps its jobs sends that one later, and tries a failed one again.
//!
//! Letters go to the agent who made the booking and to the agency itself, and an invoice to the agency alone. A
//! confirmation brings the voucher along, always without the price: an agent forwards it to the guest.

mod booking;
mod invoice;
mod offer;

use std::sync::Arc;

use abeds_auth::retail::RetailPrincipal;
use abeds_booking::post::{self, later};
use abeds_db::change_requests::Delivery;
use abeds_db::retail_bookings::{self, RetailBooking};
use abeds_db::retail_notifications::{self, Letter, Notification};
use abeds_db::{Result, credit, retail_agencies, retail_users};
use abeds_foundation::error::ApiError;
use laravel::container::Inject;
use laravel::lang;
use laravel::mail::{Attachment, Message};
use laravel::queue::{Queueable, job};
use laravel::view::{data, view};
use serde::Deserialize;

pub(crate) use self::booking::News;
use self::booking::Row;
pub(crate) use self::invoice::send_invoice;
pub use self::offer::OfferDelivery;
use crate::bookings::{has_documents, platform_booking, reach_booking};
use crate::documents::agency_of;
use crate::input::{email, language};
use crate::wording::{language_of, spoken_by, whole};
use crate::{RetailService, refused};

/// An agency is warned when less than this part of its limit is left.
const LOW: f64 = 0.10;

/// To whom a voucher goes.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct VoucherShare {
    pub email: String,
    /// Empty for the agency's.
    pub lang: String,
    pub show_price: bool,
}

/// Tells an agency about one of its bookings.
#[derive(Queueable)]
struct BookingLetter {
    booking_id: i64,
    news: News,
}

/// Brings a guest the voucher.
#[derive(Queueable)]
struct VoucherLetter {
    booking_id: i64,
    to: String,
    language: String,
    with_price: bool,
}

/// Warns every agency of a booking's chain whose credit became low by it.
#[derive(Queueable)]
struct CreditLetters {
    booking_id: i64,
}

impl RetailService {
    /// Sends the voucher of a booking to a guest. It is made and sent later, and [`letters_of`](Self::letters_of) tells
    /// what became of it.
    pub async fn share_voucher(&self, who: &RetailPrincipal, id: i64, share: VoucherShare) -> Result<()> {
        let booking = reach_booking(who, id).await?;
        let to = email("email", &share.email)?;
        if !share.lang.is_empty() {
            language("lang", share.lang.clone())?;
        }
        if !has_documents(&booking) {
            let message = "a voucher exists only for a booking the supplier accepted";
            return Err(refused(ApiError::conflict(message)));
        }
        let agency = agency_of(booking.agency_id).await;
        let letter = VoucherLetter {
            booking_id: id,
            to,
            language: language_of(&share.lang, spoken_by(agency.as_ref()), who.language()),
            with_price: share.show_price,
        };
        later(async move { letter.dispatch().await.map(drop) });
        Ok(())
    }

    /// The e-mails about a booking, the oldest first.
    pub async fn letters_of(&self, who: &RetailPrincipal, id: i64) -> Result<Vec<Notification>> {
        reach_booking(who, id).await?;
        retail_notifications::of_booking(id).await
    }
}

/// Tells the agency of a booking what happened to it. Call it once that is written down.
pub(crate) fn tell(booking_id: i64, news: News) {
    let letter = BookingLetter { booking_id, news };
    later(async move { letter.dispatch().await.map(drop) });
}

/// Warns the agencies whose credit a new booking has made low.
pub(crate) fn watch_credit(booking_id: i64) {
    let letters = CreditLetters { booking_id };
    later(async move { letters.dispatch().await.map(drop) });
}

#[job(
    name = "retail.booking-letter",
    tries = 3,
    backoff = [1.minutes(), 10.minutes()],
    timeout = 3.minutes()
)]
impl BookingLetter {
    async fn handle(self, retail: Inject<RetailService>) -> Result<()> {
        let Some(booking) = retail_bookings::find(self.booking_id).await? else {
            return Ok(());
        };
        let retail: Arc<RetailService> = retail.into();
        let agency = agency_of(booking.agency_id).await;
        let language = language_of("", spoken_by(agency.as_ref()), "en");
        lang::set_locale(&*language);
        let kind = self.news.kind(&booking);
        let is_confirmation = self.news.is_confirmation();
        let platform = if is_confirmation {
            platform_booking(&booking).await
        } else {
            None
        };
        let refunded_to_cards = match self.news {
            News::Cancelled {
                refunded_to_cards: Some(refund),
            } => refund,
            News::Cancelled { .. } if booking.is_paid_by_card() => retail.refunded_to_cards(&booking).await?,
            _ => 0.0,
        };

        let mut message = {
            let setup = retail.search.setup();
            let taxes = platform
                .as_ref()
                .and_then(|platform| retail.booked_taxes(&setup.tax_labels, &booking, platform, 0.0));
            let text = self.news.text(
                &booking,
                platform.as_ref(),
                taxes.as_ref(),
                refunded_to_cards,
                &language,
            );
            text.message(kind)
        };
        if is_confirmation && post::leaves() {
            let voucher = retail
                .voucher_of(&booking, platform.as_ref(), agency.as_ref(), language.clone(), false)
                .await;
            let filename = voucher.filename.clone();
            match voucher.to_pdf().await {
                Ok(pdf) => message = message.attach(Attachment::from_bytes(pdf, filename)),
                Err(error) => tracing::error!(%error, id = booking.id, "a confirmation goes out without its voucher"),
            }
        }

        let recipients = recipients(&booking).await?;
        deliver(
            Letter {
                agency_id: booking.agency_id,
                booking_id: Some(booking.id),
                offer_id: None,
                kind,
                language: &language,
                recipients: &recipients,
            },
            message,
        )
        .await
        .map(drop)
    }
}

#[job(
    name = "retail.voucher-letter",
    tries = 3,
    backoff = [1.minutes(), 10.minutes()],
    timeout = 3.minutes()
)]
impl VoucherLetter {
    async fn handle(self, retail: Inject<RetailService>) -> Result<()> {
        let Some(booking) = retail_bookings::find(self.booking_id).await? else {
            return Ok(());
        };
        let news = News::Voucher;
        let kind = news.kind(&booking);
        lang::set_locale(&*self.language);
        let mut message = news.text(&booking, None, None, 0.0, &self.language).message(kind);
        if post::leaves() {
            let platform = platform_booking(&booking).await;
            let agency = agency_of(booking.agency_id).await;
            let voucher = retail
                .voucher_of(
                    &booking,
                    platform.as_ref(),
                    agency.as_ref(),
                    self.language.clone(),
                    self.with_price,
                )
                .await;
            let filename = voucher.filename.clone();
            // Without the voucher the letter is worth nothing.
            message = message.attach(Attachment::from_bytes(voucher.to_pdf().await?, filename));
        }
        deliver(
            Letter {
                agency_id: booking.agency_id,
                booking_id: Some(booking.id),
                offer_id: None,
                kind,
                language: &self.language,
                recipients: &[self.to],
            },
            message,
        )
        .await
        .map(drop)
    }
}

#[job(name = "retail.credit-letters", timeout = 3.minutes())]
impl CreditLetters {
    async fn handle(self) -> Result<()> {
        let Some(booking) = retail_bookings::find(self.booking_id).await? else {
            return Ok(());
        };
        for charge in &booking.chain {
            let Some(credit) = credit::of_agency(charge.agency_id).await? else {
                continue;
            };
            let floor = credit.credit_limit * LOW;
            let before = credit.available + charge.credit_amount - charge.card_credit;
            if credit.credit_limit > 0.0 && before >= floor && credit.available < floor {
                warn(charge.agency_id, &credit).await?;
            }
        }
        Ok(())
    }
}

async fn warn(agency_id: i64, credit: &credit::AgencyCredit) -> Result<()> {
    let agency = agency_of(agency_id).await;
    let language = language_of("", spoken_by(agency.as_ref()), "en");
    lang::set_locale(&*language);
    let price = |amount| format!("{} {}", whole(amount), credit.credit_currency);
    let text = Text {
        subject: lang::get!("Your available credit is running low"),
        intro: lang::get!(
            "Your agency's available credit has fallen below 10% of its limit. Available: :left of :limit. Please contact your parent agency or ArabiaBeds to make a payment.",
            left = price(credit.available),
            limit = price(credit.credit_limit)
        ),
        rows: Vec::new(),
        notice: None,
    };
    let kind = "credit_low";
    let mailbox = retail_agencies::mailbox(agency_id).await?;
    let recipients = post::recipients(mailbox.iter().map(String::as_str));
    let letter = Letter {
        agency_id,
        booking_id: None,
        offer_id: None,
        kind,
        language: &language,
        recipients: &recipients,
    };
    deliver(letter, text.message(kind)).await.map(drop)
}

/// The agent who made the booking first, and then the agency.
async fn recipients(booking: &RetailBooking) -> Result<Vec<String>> {
    let agent = retail_users::find(booking.user_id).await?;
    let agency = retail_agencies::mailbox(booking.agency_id).await?;
    let agent = agent.iter().map(|agent| &*agent.email);
    Ok(post::recipients(agent.chain(agency.iter().map(String::as_str))))
}

/// Sends a letter and notes what became of it. `false` when nothing leaves from here. A failure is an error, so that the
/// queue tries again.
async fn deliver(letter: Letter<'_>, message: Message) -> Result<bool> {
    let delivery = post::send(letter.recipients, message).await;
    if let Err(error) = retail_notifications::note(letter, &delivery).await {
        tracing::error!(%error, ?letter, ?delivery, "what became of an e-mail to an agency is not noted");
    }
    match delivery {
        Delivery::Failed(why) => Err(abeds_db::Error::msg(format!(
            "an e-mail to agency {} ({}) was not sent: {why}",
            letter.agency_id, letter.kind
        ))),
        Delivery::Sent(_) => Ok(true),
        Delivery::Skipped(_) => Ok(false),
    }
}

/// A letter in one language.
struct Text {
    subject: String,
    /// What happened, in a sentence or two.
    intro: String,
    rows: Vec<Row>,
    notice: Option<String>,
}

impl Text {
    fn message(self, kind: &str) -> Message {
        let Self {
            subject,
            intro,
            rows,
            notice,
        } = self;
        let footer = lang::get!("This is an automatic message from ArabiaBeds. Please do not reply.");
        let details: String = rows.iter().map(Row::as_line).collect();
        let small_print = notice.iter().chain([&footer]).map(|text| format!("\n{text}\n"));
        let plain = format!(
            "{intro}\n{}{details}{}",
            if details.is_empty() { "" } else { "\n" },
            small_print.collect::<String>()
        );
        Message::new()
            .subject(subject)
            .text(plain)
            .html(view("retail::letter", data! { intro, rows, notice, footer }))
            .tag("category", format!("retail-{}", kind.replace('_', "-")))
    }
}
