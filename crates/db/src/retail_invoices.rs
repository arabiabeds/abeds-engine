//! `own_portal.retail_booking_invoices`: the invoice our accounting made for a booking of the retail site.
//!
//! A booking has one at most. Who put it there, replaced it or took it away is in `retail_booking_invoice_events`.

use jiff::Timestamp;
use jiff::civil::Date;
use laravel::Result;
use laravel::db::{self, Transaction};
use serde::Serialize;

use crate::Money;

/// An invoice without its file.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Invoice {
    pub booking_id: i64,
    pub invoice_number: String,
    pub invoice_date: Date,
    pub amount: f64,
    pub currency: String,
    /// `manual_upload`, or the system it came from.
    pub source: String,
    pub filename: String,
    pub has_file: bool,
    pub size_bytes: i32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub uploaded_by: String,
    pub uploaded_at: Timestamp,
}

/// An invoice an operator uploads. The fields are those of [`Invoice`].
#[derive(Clone, Debug)]
pub struct NewInvoice {
    pub invoice_number: String,
    pub invoice_date: Date,
    pub amount: f64,
    pub currency: String,
    pub filename: String,
    pub pdf: Vec<u8>,
}

const UPLOADED: &str = "manual_upload";

pub async fn of_bookings(booking_ids: &[i64]) -> Result<Vec<Invoice>> {
    if booking_ids.is_empty() {
        return Ok(Vec::new());
    }
    db::query!(
        "SELECT booking_id, invoice_number, invoice_date, amount::float8 AS amount, btrim(currency) AS currency, source,
             filename, data IS NOT NULL AS has_file, coalesce(octet_length(data), 0) AS size_bytes, uploaded_by,
             uploaded_at
         FROM own_portal.retail_booking_invoices WHERE booking_id IN ({...booking_ids})"
    )
    .select_as()
    .await
}

/// The name of the file and the file itself. `None` also for an invoice that came without one.
pub async fn file_of(booking_id: i64) -> Result<Option<(String, Vec<u8>)>> {
    db::query!(
        "SELECT filename, data FROM own_portal.retail_booking_invoices
         WHERE booking_id = {booking_id} AND data IS NOT NULL"
    )
    .select_one_as()
    .await
}

/// Gives a booking its invoice, in place of the one it may have.
pub async fn set(tx: &mut Transaction<'_>, booking_id: i64, invoice: NewInvoice, actor: &str) -> Result<()> {
    let NewInvoice {
        invoice_number,
        invoice_date,
        amount,
        currency,
        filename,
        pdf,
    } = invoice;
    let amount = Money(amount);
    // Only a row that was there before has an `xmax`.
    let has_replaced = db::query!(
        tx,
        "INSERT INTO own_portal.retail_booking_invoices
             (booking_id, invoice_number, invoice_date, amount, currency, source, filename, content_type, data,
              uploaded_by, uploaded_at)
         VALUES ({booking_id}, {invoice_number}, {invoice_date}, {amount}, {currency}, {UPLOADED}, {filename},
                 'application/pdf', {pdf}, {actor}, now())
         ON CONFLICT (booking_id) DO UPDATE SET
             invoice_number = excluded.invoice_number, invoice_date = excluded.invoice_date, amount = excluded.amount,
             currency = excluded.currency, source = excluded.source, filename = excluded.filename,
             content_type = excluded.content_type, data = excluded.data, uploaded_by = excluded.uploaded_by,
             uploaded_at = excluded.uploaded_at
         RETURNING xmax <> 0"
    )
    .scalar::<bool>()
    .await?;
    let action = if has_replaced == Some(true) {
        "replace"
    } else {
        "upload"
    };
    note(tx, booking_id, action, (&invoice_number, UPLOADED), actor).await
}

/// `false` when the booking had none.
pub async fn delete(tx: &mut Transaction<'_>, booking_id: i64, actor: &str) -> Result<bool> {
    let deleted: Option<(String, String)> = db::query!(
        tx,
        "DELETE FROM own_portal.retail_booking_invoices WHERE booking_id = {booking_id}
         RETURNING invoice_number, source"
    )
    .select_one_as()
    .await?;
    let Some((number, source)) = deleted else {
        return Ok(false);
    };
    note(tx, booking_id, "delete", (&number, &source), actor).await?;
    Ok(true)
}

async fn note(
    tx: &mut Transaction<'_>,
    booking_id: i64,
    action: &str,
    (number, source): (&str, &str),
    actor: &str,
) -> Result<()> {
    db::query!(
        tx,
        "INSERT INTO own_portal.retail_booking_invoice_events (booking_id, action, invoice_number, source, actor)
         VALUES ({booking_id}, {action}, {number}, {source}, {actor})"
    )
    .insert()
    .await?;
    Ok(())
}
