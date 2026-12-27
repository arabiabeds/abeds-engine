//! The invoice of a booking: a PDF our accounting made, and what stands on it.

use abeds_auth::internal::Operator;
use abeds_foundation::error::ApiError;
use abeds_retail::{InvoiceForm, RetailService};
use axum::Extension;
use laravel::http::UploadedFile;
use laravel::prelude::*;

use crate::http::answers::{answer, id, refused};
use crate::http::handlers::retail::{Paper, pdf};

/// Everything can be missing here, so that whoever fills it in is told in the words of the portal. An empty field counts
/// as missing. The route has checked who that is.
#[laravel::input]
#[validate(anyone)]
pub struct Form {
    invoice_number: Option<String>,
    invoice_date: Option<String>,
    amount: Option<String>,
    currency: Option<String>,
    file: Option<UploadedFile>,
}

pub async fn show(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Params(booking): Params<String>,
    Query(wanted): Query<Paper>,
) -> laravel::Result<Response> {
    let booking_id = id("booking_id", &booking)?;
    let invoice = service.desk(&operator).invoice(booking_id).await?;
    Ok(pdf(&invoice.filename, &wanted, invoice.pdf))
}

/// Takes the place of the invoice the booking may have.
pub async fn store(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Params(booking): Params<String>,
    Valid(form): Valid<Form>,
) -> laravel::Result<Response> {
    let booking_id = id("booking_id", &booking)?;
    let invalid = |field, message| refused(ApiError::invalid(message).with_field(field));
    let Ok(amount) = form.amount.unwrap_or_default().parse() else {
        return Err(invalid("amount", "the amount must be a number"));
    };
    let Some(file) = form.file else {
        return Err(invalid("file", "the invoice PDF is required (form field file)"));
    };
    let form = InvoiceForm {
        number: form.invoice_number.unwrap_or_default(),
        date: form.invoice_date.unwrap_or_default(),
        amount,
        currency: form.currency.unwrap_or_default(),
        filename: file.client_name().to_owned(),
        pdf: file.bytes().await?.to_vec(),
    };
    let invoice = service.desk(&operator).set_invoice(booking_id, form).await?;
    answer(StatusCode::CREATED, &invoice)
}

pub async fn destroy(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Params(booking): Params<String>,
) -> laravel::Result<StatusCode> {
    let booking_id = id("booking_id", &booking)?;
    service.desk(&operator).delete_invoice(booking_id).await?;
    Ok(StatusCode::NO_CONTENT)
}
