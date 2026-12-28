//! The letter that brings an agency the invoice of a booking.

use abeds_booking::post::{self, later};
use abeds_db::retail_bookings::{self, RetailBooking};
use abeds_db::retail_invoices::{self, Invoice};
use abeds_db::retail_notifications::Letter;
use abeds_db::{Result, retail_agencies};
use jiff::Timestamp;
use laravel::lang;
use laravel::mail::Attachment;
use laravel::queue::{Queueable, job};

use super::booking::{Row, stay};
use super::{Text, deliver};
use crate::documents::agency_of;
use crate::wording::{day, language_of, spoken_by, with_cents};

#[derive(Queueable)]
struct InvoiceLetter {
    booking_id: i64,
    uploaded_at: Timestamp,
}

/// Sends an invoice to the agency, and to no single agent: it is for the agency's own accounting.
pub(crate) fn send_invoice(invoice: &Invoice) {
    let letter = InvoiceLetter {
        booking_id: invoice.booking_id,
        uploaded_at: invoice.uploaded_at,
    };
    later(async move { letter.dispatch().await.map(drop) });
}

#[job(
    name = "retail.invoice-letter",
    tries = 3,
    backoff = [1.minutes(), 10.minutes()],
    timeout = 3.minutes()
)]
impl InvoiceLetter {
    async fn handle(self) -> Result<()> {
        let Some(booking) = retail_bookings::find(self.booking_id).await? else {
            return Ok(());
        };
        // One that was taken away is not sent any more, and one that took its place has its own letter.
        let invoice = retail_invoices::of_bookings(&[booking.id]).await?.pop();
        let Some(invoice) = invoice.filter(|invoice| invoice.uploaded_at == self.uploaded_at) else {
            return Ok(());
        };
        let agency = agency_of(booking.agency_id).await;
        let language = language_of("", spoken_by(agency.as_ref()), "en");
        lang::set_locale(&*language);

        let kind = "invoice_uploaded";
        let mut message = text(&booking, &invoice).message(kind);
        if post::leaves()
            && let Some((filename, pdf)) = retail_invoices::file_of(booking.id).await?
        {
            message = message.attach(Attachment::from_bytes(pdf, filename));
        }
        let mailbox = retail_agencies::mailbox(booking.agency_id).await?;
        let recipients = post::recipients(mailbox.iter().map(String::as_str));
        let letter = Letter {
            agency_id: booking.agency_id,
            booking_id: Some(booking.id),
            offer_id: None,
            kind,
            language: &language,
            recipients: &recipients,
        };
        deliver(letter, message).await.map(drop)
    }
}

fn text(booking: &RetailBooking, invoice: &Invoice) -> Text {
    let amount = format!("{} {}", with_cents(invoice.amount), invoice.currency);
    let mut rows = stay(booking, None);
    rows.extend([
        Row::new(lang::get!("Invoice number"), &*invoice.invoice_number),
        Row::new(lang::get!("Invoice date"), day(invoice.invoice_date)),
        Row::new(lang::get!("Invoice amount"), amount),
    ]);
    Text {
        subject: lang::get!(
            "Invoice :number, :hotel",
            number = &invoice.invoice_number,
            hotel = &booking.hotel_name
        ),
        intro: lang::get!(
            "The invoice for your booking has been issued and is attached. You can also download it from the booking page."
        ),
        rows,
        notice: None,
    }
}
