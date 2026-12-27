//! Invoices: the legal documents our accounting makes outside of here once a guest has left.
//!
//! An operator uploads the PDF and says what stands on it. The agency gets it by e-mail and finds it at its booking.

use abeds_db::retail_bookings::{self, RetailBooking};
use abeds_db::retail_invoices::{self, Invoice, NewInvoice};
use abeds_db::{Result, retail_agencies};
use abeds_foundation::error::ApiError;
use abeds_search::round2;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{ToSpan, Unit};
use laravel::db;
use serde::Serialize;

use crate::bookings::has_documents;
use crate::documents::{Upload, own_price};
use crate::input::{currency, invalid};
use crate::wording::guest_of;
use crate::{OperatorDesk, letters, no_such, refused};

/// Days after the guest has left. That is when our accounting makes the invoices.
pub const INVOICE_DUE_AFTER: i64 = 4;
/// In bytes. The table takes no more either.
pub const MAX_INVOICE: usize = 10 << 20;
const MAX_NUMBER: usize = 64;
const MAX_AMOUNT: f64 = 1e10;
const MAX_FILENAME: usize = 120;

/// An invoice as it was filled in.
#[derive(Debug, Default)]
pub struct InvoiceForm {
    pub number: String,
    pub date: String,
    pub amount: f64,
    pub currency: String,
    /// The name the file had on the operator's computer.
    pub filename: String,
    pub pdf: Vec<u8>,
}

/// A booking to be invoiced, and its invoice once there is one.
#[derive(Debug, Serialize)]
pub struct InvoicedBooking {
    pub id: i64,
    pub reference: String,
    pub agency_id: i64,
    pub agency_name: String,
    pub hotel: String,
    pub guest: String,
    pub checkin: Date,
    pub checkout: Date,
    pub status: String,
    /// What the agency pays for it, in the currency of its ledger.
    pub amount: f64,
    pub currency: String,
    /// Negative before the guest leaves.
    pub days_since_checkout: i32,
    pub invoice: Option<Invoice>,
}

impl OperatorDesk<'_> {
    /// One page of the bookings a supplier has accepted, and how many there are. `text` looks for some of them, and
    /// `only_due` leaves those that wait for their invoice.
    pub async fn bookings_to_invoice(
        &self,
        only_due: bool,
        text: &str,
        limit: i64,
        offset: i64,
    ) -> Result<(u64, Vec<InvoicedBooking>)> {
        let today = TimeZone::UTC.to_datetime((self.retail.clock)()).date();
        let left_by = only_due.then(|| today - INVOICE_DUE_AFTER.days());
        let organization_id = self.operator.organization_id;
        let (total, bookings) = retail_bookings::to_invoice(organization_id, left_by, text, limit, offset).await?;
        let ids: Vec<i64> = bookings.iter().map(|booking| booking.id).collect();
        let mut invoices = retail_invoices::of_bookings(&ids).await?;
        let invoiced = |booking: RetailBooking| {
            let invoice = invoices.iter().position(|invoice| invoice.booking_id == booking.id);
            let (amount, currency) = own_price(&booking);
            let since = booking.checkout.until((Unit::Day, today)).map(|span| span.get_days());
            InvoicedBooking {
                id: booking.id,
                amount,
                currency: currency.to_owned(),
                guest: guest_of(&booking),
                days_since_checkout: since.unwrap_or_default(),
                invoice: invoice.map(|at| invoices.swap_remove(at)),
                reference: booking.itinerary_id.unwrap_or_default(),
                agency_id: booking.agency_id,
                agency_name: booking.agency_name,
                hotel: booking.hotel_name,
                checkin: booking.checkin,
                checkout: booking.checkout,
                status: booking.status,
            }
        };
        Ok((total, bookings.into_iter().map(invoiced).collect()))
    }

    pub async fn invoice(&self, booking_id: i64) -> Result<Upload> {
        self.reach_booking(booking_id).await?;
        let file = retail_invoices::file_of(booking_id).await?;
        let (filename, pdf) = file.ok_or_else(|| no_such("invoice"))?;
        Ok(Upload { filename, pdf })
    }

    /// Gives a booking its invoice, in place of the one it may have, and sends it to the agency.
    pub async fn set_invoice(&self, booking_id: i64, form: InvoiceForm) -> Result<Invoice> {
        let booking = self.reach_booking(booking_id).await?;
        if !has_documents(&booking) {
            let message = "an invoice can be attached only to a booking the supplier accepted";
            return Err(refused(ApiError::conflict(message)));
        }
        let invoice = form.check()?;
        db::transaction(async |tx| retail_invoices::set(tx, booking_id, invoice.clone(), &self.operator.name).await)
            .await?;
        let stored = retail_invoices::of_bookings(&[booking_id]).await?.pop();
        let stored = stored.ok_or_else(|| no_such("invoice"))?;
        letters::send_invoice(&stored);
        Ok(stored)
    }

    pub async fn delete_invoice(&self, booking_id: i64) -> Result<()> {
        self.reach_booking(booking_id).await?;
        let deleted = db::transaction(async |tx| retail_invoices::delete(tx, booking_id, &self.operator.name).await);
        if deleted.await? {
            Ok(())
        } else {
            Err(no_such("invoice"))
        }
    }

    /// A booking of an agency of the operator's organization.
    async fn reach_booking(&self, id: i64) -> Result<RetailBooking> {
        let booking = retail_bookings::find(id).await?.ok_or_else(|| no_such("booking"))?;
        let agency = retail_agencies::find_below(booking.agency_id, booking.agency_id).await?;
        let is_ours = agency.is_some_and(|agency| agency.organization_id == self.operator.organization_id);
        if is_ours { Ok(booking) } else { Err(no_such("booking")) }
    }
}

impl InvoiceForm {
    fn check(self) -> Result<NewInvoice> {
        let number = self.number.trim();
        if number.is_empty() {
            return Err(invalid("invoice_number", "the invoice number is required"));
        }
        if number.len() > MAX_NUMBER || number.chars().any(char::is_control) {
            let message = "the invoice number must be at most 64 printable characters";
            return Err(invalid("invoice_number", message));
        }
        let Some(date) = day(&self.date) else {
            return Err(invalid("invoice_date", "the invoice date must be YYYY-MM-DD"));
        };
        // Nobody writes an invoice over less than a cent, and the table would take it for nothing.
        let amount = round2(self.amount);
        if !(amount > 0.0 && amount <= MAX_AMOUNT) {
            return Err(invalid("amount", "the amount must be a positive number"));
        }
        let Ok(currency) = currency("currency", &self.currency) else {
            return Err(invalid("currency", "the currency must be a three-letter code"));
        };
        // What the browser says about a file is only its name.
        let problem = match &*self.pdf {
            [] => Some("the invoice file is empty"),
            pdf if pdf.len() > MAX_INVOICE => Some("the invoice file is larger than 10 MB"),
            pdf if !pdf.starts_with(b"%PDF-") => Some("the invoice must be a PDF file"),
            _ => None,
        };
        if let Some(message) = problem {
            return Err(invalid("file", message));
        }
        Ok(NewInvoice {
            filename: filename(&self.filename, number),
            invoice_number: number.to_owned(),
            invoice_date: date,
            amount,
            currency,
            pdf: self.pdf,
        })
    }
}

/// Only `YYYY-MM-DD`. The type alone would also take a time behind it, and drop that.
fn day(text: &str) -> Option<Date> {
    Date::strptime("%Y-%m-%d", text).ok().filter(|_| text.len() == 10)
}

/// The name the invoice is stored and downloaded under: the one it had, in letters that are safe everywhere, or else
/// one made of its number.
fn filename(uploaded: &str, number: &str) -> String {
    let safe = |text: &str| {
        let letter = |letter: char| {
            let is_safe = letter.is_ascii_alphanumeric() || matches!(letter, '.' | '-' | '_');
            if is_safe { letter } else { '_' }
        };
        let text: String = text.chars().map(letter).collect();
        text.trim_matches(['.', '_']).to_owned()
    };
    let name = safe(uploaded.rsplit(['/', '\\']).next().unwrap_or_default());
    let name = if name.is_empty() || name.len() > MAX_FILENAME {
        format!("invoice-{}", safe(number))
    } else {
        name
    };
    if name.to_ascii_lowercase().ends_with(".pdf") {
        name
    } else {
        format!("{name}.pdf")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form() -> InvoiceForm {
        InvoiceForm {
            number: " INV-7 ".to_owned(),
            date: "2026-05-04".to_owned(),
            amount: 120.456,
            currency: "usd".to_owned(),
            filename: "May 4.pdf".to_owned(),
            pdf: b"%PDF-1.7 and so on".to_vec(),
        }
    }

    #[test]
    fn an_invoice_is_stored_the_way_it_is_printed() {
        let invoice = form().check().unwrap();
        assert_eq!(invoice.invoice_number, "INV-7");
        assert_eq!(invoice.invoice_date, jiff::civil::date(2026, 5, 4));
        assert_eq!((invoice.amount, &*invoice.currency), (120.46, "USD"));
        assert_eq!(invoice.filename, "May_4.pdf");
    }

    #[test]
    fn what_makes_no_sense_on_an_invoice_is_refused() {
        type Mistake = (&'static str, fn(&mut InvoiceForm));
        let mistakes: [Mistake; 14] = [
            ("invoice_number", |form| form.number = "  ".to_owned()),
            ("invoice_number", |form| form.number = "7".repeat(65)),
            ("invoice_number", |form| form.number = "7\n8".to_owned()),
            ("invoice_date", |form| form.date = "04.05.2026".to_owned()),
            ("invoice_date", |form| form.date = "2026-02-30".to_owned()),
            ("invoice_date", |form| form.date = "2026-05-04T10:00".to_owned()),
            ("amount", |form| form.amount = 0.004),
            ("amount", |form| form.amount = -1.0),
            ("amount", |form| form.amount = f64::NAN),
            ("amount", |form| form.amount = 2e10),
            ("currency", |form| form.currency = "$".to_owned()),
            ("file", |form| form.pdf.clear()),
            ("file", |form| form.pdf = b"<html>".to_vec()),
            ("file", |form| form.pdf.resize(MAX_INVOICE + 1, b' ')),
        ];
        for (at, (field, mistake)) in mistakes.into_iter().enumerate() {
            let mut form = form();
            mistake(&mut form);
            let error = form.check().unwrap_err();
            let error = error.downcast_ref::<ApiError>().unwrap();
            assert_eq!(error.field, field, "mistake {at}");
        }
    }

    #[test]
    fn a_file_keeps_its_name_as_far_as_it_is_safe() {
        assert_eq!(filename(r"C:\bills\May 4.PDF", "7"), "May_4.PDF");
        assert_eq!(filename("../../etc/passwd", "7"), "passwd.pdf");
        assert_eq!(filename("fatura-ş.pdf", "7"), "fatura-_.pdf");
        assert_eq!(filename("", "2026/7"), "invoice-2026_7.pdf");
        assert_eq!(filename(&"a".repeat(121), "7"), "invoice-7.pdf");
    }
}
