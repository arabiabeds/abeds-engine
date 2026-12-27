//! The lines of a booking: with which supplier it is, and what that costs us.
//!
//! The client sees none of this. It paid for a stay, and which supplier keeps it is between that supplier and us. Only the
//! hotel's number of a line can become the number of the booking.

use abeds_db::booking_lines::{self, BookingLine, NewLine, Replaced, Standing};
use abeds_db::bookings::{self, Booking};
use abeds_db::suppliers;
use abeds_foundation::error::ApiError;
use abeds_search::normalize_currency;
use laravel::db::{self, Transaction};
use serde::Deserialize;

use super::checked_number;
use crate::BookingService;
use crate::booked::not_found;
use crate::failure::failed;
use crate::ledger::in_books;
use crate::stay::invalid;

/// The only supplier whose catalogue we keep, so a line without one means it.
const USUAL_SUPPLIER: &str = "expedia";
const USUAL_CURRENCY: &str = "USD";

/// Stands on a line that an operator replaced, whoever that was.
const BY_OPERATOR: &str = "backoffice_operator";

/// The columns for the codes of a supplier have no room for more.
const MAX_CODE: usize = 64;

/// The first amount with too many digits for its column. The one in SAR has two digits more.
const TOO_MUCH: f64 = 1e8;
const TOO_MUCH_SAR: f64 = 1e10;

/// What an operator arranged with a supplier. The names are those of the JSON body.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct LineForm {
    /// `expedia` when it is empty.
    pub supplier_code: String,
    pub room_id: String,
    pub room_name: String,
    pub rate_plan_id: String,
    pub board_type: String,
    /// Only for a further line; one when it is missing. A line that replaces another has as many rooms as that one.
    pub room_count: i16,
    pub cost: f64,
    /// USD when it is empty.
    pub cost_currency: String,
    /// The line to replace, and why. Only for a replacement.
    pub from_line_id: i64,
    pub rebook_reason: String,
}

#[derive(Clone, Debug)]
pub struct LineAdded {
    pub line: BookingLine,
    pub supplier_code: String,
}

impl BookingService {
    /// Writes down a further supplier for a part of the booking.
    pub async fn add_line(&self, itinerary_id: &str, form: &LineForm) -> Result<LineAdded, ApiError> {
        let line = self.checked_line(form).await?;
        let added = db::transaction(async |tx| {
            let Some(booking) = bookings::lock(tx, itinerary_id, None).await? else {
                return Ok(Err(not_found(itinerary_id)));
            };
            written(tx, &booking, &line).await.map(Ok)
        });
        added
            .await
            .map_err(|error| failed("the line could not be added", &error))?
    }

    /// Moves a part of the booking to another supplier. The old line stays, cancelled, and the new one points to it.
    ///
    /// Cancelling at the old supplier is up to the operator: we do not know whether they have done it already.
    pub async fn replace_line(&self, itinerary_id: &str, form: &LineForm) -> Result<LineAdded, ApiError> {
        let old_id = form.from_line_id;
        if old_id == 0 {
            return Err(invalid("from_line_id", "from_line_id is required"));
        }
        let line = self.checked_line(form).await?;
        let replaced = db::transaction(async |tx| {
            let Some(booking) = bookings::lock(tx, itinerary_id, None).await? else {
                return Ok(Err(no_such_line(old_id, itinerary_id)));
            };
            let Some(old) = booking_lines::lock(tx, &booking.booking_id, old_id).await? else {
                return Ok(Err(no_such_line(old_id, itinerary_id)));
            };
            if !old.is_live {
                let message = format!("line {old_id} is cancelled or was replaced before; it cannot be replaced");
                return Ok(Err(ApiError::conflict(message)));
            }
            let line = NewLine {
                room_count: old.room_count,
                replaces: Some(Replaced {
                    line_id: old_id,
                    by: BY_OPERATOR,
                    reason: &form.rebook_reason,
                }),
                ..line
            };
            let line = written(tx, &booking, &line).await?;
            booking_lines::cancel(tx, &booking.booking_id, old_id).await?;
            Ok::<_, laravel::Error>(Ok(line))
        });
        replaced
            .await
            .map_err(|error| failed("the line could not be replaced", &error))?
    }

    /// Writes the number under which the hotel knows a line. The client reads one number, that of the booking. So this one
    /// becomes it, unless the booking has the number of another line.
    pub async fn write_line_number(&self, itinerary_id: &str, line_id: i64, number: &str) -> Result<String, ApiError> {
        let number = checked_number(number)?;
        let written = db::transaction(async |tx| {
            let Some((booking, line)) = locked(tx, itinerary_id, line_id).await? else {
                return Ok(false);
            };
            booking_lines::write_confirmation_number(tx, line_id, number).await?;
            let shown = booking.hotel_confirmation_number.trim();
            if shown.is_empty() || shown == line.hotel_confirmation_number {
                bookings::write_confirmation_number(tx, &booking.booking_id, number).await?;
                if shown != number {
                    self.tell_now(tx, "booking.hcn_updated", itinerary_id).await?;
                }
            }
            Ok::<_, laravel::Error>(true)
        });
        let written = written
            .await
            .map_err(|error| failed("hotel confirmation number could not be written", &error))?;
        match written {
            true => Ok(number.to_owned()),
            false => Err(no_such_line(line_id, itinerary_id)),
        }
    }

    /// Takes a line out of the booking, which itself stays as it is.
    pub async fn drop_line(&self, itinerary_id: &str, line_id: i64) -> Result<(), ApiError> {
        let cancelled = db::transaction(async |tx| {
            let Some((booking, _)) = locked(tx, itinerary_id, line_id).await? else {
                return Ok(false);
            };
            booking_lines::cancel(tx, &booking.booking_id, line_id).await
        });
        match cancelled
            .await
            .map_err(|error| failed("the line could not be cancelled", &error))?
        {
            true => Ok(()),
            false => Err(no_such_line(line_id, itinerary_id)),
        }
    }

    /// The line as far as it can be checked without its booking, with our cost in the currencies of the books.
    async fn checked_line<'a>(&self, form: &'a LineForm) -> Result<NewLine<'a>, ApiError> {
        if form.cost <= 0.0 {
            return Err(invalid("cost", "cost must be positive"));
        }
        for (field, code) in [("room_id", &form.room_id), ("board_type", &form.board_type)] {
            if code.chars().count() > MAX_CODE {
                return Err(invalid(field, format!("{field} is limited to {MAX_CODE} characters")));
            }
        }
        let (supplier_id, supplier_code) = supplier(&form.supplier_code).await?;
        let currency = match form.cost_currency.trim() {
            "" => USUAL_CURRENCY.to_owned(),
            currency => normalize_currency(currency).into(),
        };
        let cost_ledger = in_books(form.cost, &currency, &self.search.setup().fx)?;
        if [form.cost, cost_ledger.usd, cost_ledger.eur]
            .iter()
            .any(|amount| *amount >= TOO_MUCH)
            || cost_ledger.sar >= TOO_MUCH_SAR
        {
            return Err(invalid("cost", "cost is too large"));
        }
        Ok(NewLine {
            supplier_id,
            supplier_code,
            room_id: &form.room_id,
            room_name: &form.room_name,
            rate_plan_id: &form.rate_plan_id,
            board_type: &form.board_type,
            room_count: form.room_count.max(1),
            cost: form.cost,
            currency,
            cost_ledger,
            replaces: None,
        })
    }
}

/// The supplier with this code. An operator types it, so one that does not exist is their mistake.
async fn supplier(code: &str) -> Result<(i64, String), ApiError> {
    let code = match code.trim() {
        "" => USUAL_SUPPLIER.to_owned(),
        code => code.to_lowercase(),
    };
    let ids = suppliers::ids_by_code(&code).await;
    let ids = ids.map_err(|error| failed("the supplier could not be looked up", &error))?;
    match ids[..] {
        [id] => Ok((id, code)),
        [] => {
            let message = format!("supplier_code {code} does not match any supplier");
            Err(invalid("supplier_code", message))
        }
        _ => {
            let message = format!("supplier_code {code} is used by several organizations");
            Err(invalid("supplier_code", message))
        }
    }
}

async fn written(tx: &mut Transaction<'_>, booking: &Booking, line: &NewLine<'_>) -> laravel::Result<LineAdded> {
    let id = booking_lines::add(tx, &booking.booking_id, line).await?;
    let lines = booking_lines::of_booking(&booking.booking_id).await?;
    let written = lines.into_iter().find(|line| Some(line.id) == id);
    Ok(LineAdded {
        line: written.ok_or_else(|| laravel::Error::msg("a line was not written"))?,
        supplier_code: line.supplier_code.clone(),
    })
}

/// Locks the booking and then its line, in the order in which a cancellation takes them.
async fn locked(
    tx: &mut Transaction<'_>,
    itinerary_id: &str,
    line_id: i64,
) -> laravel::Result<Option<(Booking, Standing)>> {
    let Some(booking) = bookings::lock(tx, itinerary_id, None).await? else {
        return Ok(None);
    };
    let line = booking_lines::lock(tx, &booking.booking_id, line_id).await?;
    Ok(line.map(|line| (booking, line)))
}

fn no_such_line(line_id: i64, itinerary_id: &str) -> ApiError {
    ApiError::not_found(format!("line {line_id} not found for itinerary {itinerary_id}"))
}
