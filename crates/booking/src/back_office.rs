//! What our operators do to bookings from the back office, whoever made them.
//!
//! ```text
//! back_office   the numbers of the day, the hotel's yes, what waits for somebody to look at it
//!   lines       with which suppliers a booking is: a further line, or one in place of another
//!   rooms       cancellations of single rooms that nobody knows the end of
//!   requests    wishes that a supplier was asked by e-mail
//! ```
//!
//! Outside of the platform an operator talks to the supplier and the hotel, and here they write down what came of it.
//! So no supplier is told anything, except by the letter that is sent once more. The client of a booking is told about
//! everything it can see of it.

mod lines;
mod requests;
mod rooms;

use abeds_db::booking_changes::{self, Watched};
use abeds_db::booking_lines::{self, BookingLine};
use abeds_db::bookings::{self, Booking};
use abeds_db::follow_ups::{self, Confirming};
use abeds_db::operator_actions::{self, OnBehalf, Recorded};
use abeds_db::price_disputes::{self, PriceDispute};
use abeds_db::stats::{self, Overview, Volume};
use abeds_foundation::error::ApiError;
use laravel::db;

pub use self::lines::{LineAdded, LineForm};
pub use self::rooms::{RoomSettled, RoomVerdict};

use crate::BookingService;
use crate::booked::not_found;
use crate::failure::failed;
use crate::stay::invalid;

/// The columns for a hotel's number have no room for more.
const MAX_NUMBER: usize = 255;

/// The most characters of a note.
const MAX_NOTE: usize = 2000;

/// A booking with all that only we may know of it.
#[derive(Clone, Debug)]
pub struct File {
    pub booking: Booking,
    pub lines: Vec<BookingLine>,
    /// An operator made it for an agency.
    pub on_behalf: Option<OnBehalf>,
    /// What operators did to the booking of an agency later.
    pub actions: Vec<Recorded>,
    /// The supplier has to be asked yet whether there is such a booking.
    pub follow_up: Option<Confirming>,
}

/// One part of a list, and how long the whole list is.
#[derive(Clone, Debug)]
pub struct Listed<T> {
    pub total: i64,
    pub rows: Vec<T>,
}

impl BookingService {
    pub async fn overview(&self) -> Result<(Overview, Vec<Volume>), ApiError> {
        let failed = |error| failed("back-office numbers could not be read", &error);
        let overview = stats::overview().await.map_err(failed)?;
        Ok((overview, stats::volumes().await.map_err(failed)?))
    }

    pub async fn file(&self, itinerary_id: &str) -> Result<File, ApiError> {
        let failed = |error| failed("booking lookup failed", &error);
        let booking = bookings::find(itinerary_id, None).await.map_err(failed)?;
        let booking = booking.ok_or_else(|| not_found(itinerary_id))?;
        Ok(File {
            lines: booking_lines::of_booking(&booking.booking_id).await.map_err(failed)?,
            on_behalf: operator_actions::on_behalf(itinerary_id).await.map_err(failed)?,
            actions: operator_actions::after_booking(itinerary_id).await.map_err(failed)?,
            follow_up: follow_ups::confirming(&booking.booking_id).await.map_err(failed)?,
            booking,
        })
    }

    /// Writes the number under which the hotel knows a booking, and gives it as it is stored. An empty one takes it back.
    pub async fn write_hotel_number(&self, itinerary_id: &str, number: &str) -> Result<String, ApiError> {
        let number = checked_number(number)?;
        let written = db::transaction(async |tx| {
            let Some(before) = bookings::lock(tx, itinerary_id, None).await? else {
                return Ok(false);
            };
            bookings::write_confirmation_number(tx, &before.booking_id, number).await?;
            if before.hotel_confirmation_number != number {
                self.tell_now(tx, "booking.hcn_updated", itinerary_id).await?;
            }
            Ok::<_, laravel::Error>(true)
        });
        let written = written
            .await
            .map_err(|error| failed("hotel confirmation number could not be written", &error))?;
        written
            .then(|| number.to_owned())
            .ok_or_else(|| not_found(itinerary_id))
    }

    /// The hotel has said yes to a booking on request. Gives the status that is stored afterwards, because a booking that
    /// was not waiting stays as it is: one that is cancelled is not brought back.
    pub async fn confirm(&self, itinerary_id: &str) -> Result<String, ApiError> {
        let status = db::transaction(async |tx| {
            let Some(before) = bookings::lock(tx, itinerary_id, None).await? else {
                return Ok(None);
            };
            if before.status != "PENDING" {
                return Ok(Some(before.status));
            }
            bookings::confirm(tx, &before.booking_id).await?;
            self.tell_now(tx, "booking.confirmed", itinerary_id).await?;
            Ok::<_, laravel::Error>(Some("CONFIRMED".to_owned()))
        });
        let status = status
            .await
            .map_err(|error| failed("the booking could not be confirmed", &error))?;
        status.ok_or_else(|| not_found(itinerary_id))
    }

    /// The changes of stays with this status. `attention` stands for those that may have left somebody with two bookings
    /// or with none, and an empty text for all.
    pub async fn watched_changes(&self, status: &str, offset: i64, limit: i64) -> Result<Listed<Watched>, ApiError> {
        let statuses: &[&str] = match status {
            "" => &[],
            "attention" => &[
                "new_booked_old_cancel_unknown",
                "awaiting_new_confirmation",
                "in_progress",
            ],
            "in_progress" | "awaiting_new_confirmation" | "completed" | "new_booked_old_cancel_unknown" | "failed" => {
                &[status]
            }
            _ => {
                let message = "status must be attention, in_progress, awaiting_new_confirmation, completed, \
                               new_booked_old_cancel_unknown or failed";
                return Err(invalid("status", message));
            }
        };
        let failed = |error| failed("booking changes could not be listed", &error);
        Ok(Listed {
            total: booking_changes::count(statuses).await.map_err(failed)?,
            rows: booking_changes::page(statuses, offset, limit).await.map_err(failed)?,
        })
    }

    pub async fn price_disputes(
        &self,
        status: &str,
        offset: i64,
        limit: i64,
    ) -> Result<Listed<PriceDispute>, ApiError> {
        if !["", "open", "resolved", "rejected"].contains(&status) {
            return Err(invalid("status", "status must be open, resolved or rejected"));
        }
        let failed = |error| failed("price disputes could not be listed", &error);
        Ok(Listed {
            total: price_disputes::count(status).await.map_err(failed)?,
            rows: price_disputes::page(status, offset, limit).await.map_err(failed)?,
        })
    }

    /// A dispute is settled once. What the first operator found out is not written over by a second one.
    pub async fn settle_price_dispute(
        &self,
        id: i64,
        status: &str,
        notes: &str,
        operator: &str,
    ) -> Result<PriceDispute, ApiError> {
        if !["resolved", "rejected"].contains(&status) {
            return Err(invalid("status", "status must be resolved or rejected"));
        }
        if notes.chars().count() > MAX_NOTE {
            return Err(invalid("notes", format!("notes are limited to {MAX_NOTE} characters")));
        }
        let failed = |error| failed("the price dispute could not be settled", &error);
        let settled = price_disputes::settle(id, status, notes.trim(), operator).await;
        if let Some(settled) = settled.map_err(failed)? {
            return Ok(settled);
        }
        Err(match price_disputes::exists(id).await.map_err(failed)? {
            true => ApiError::conflict("this price dispute is already settled"),
            false => ApiError::not_found(format!("no such price dispute: {id}")),
        })
    }
}

fn checked_number(number: &str) -> Result<&str, ApiError> {
    let number = number.trim();
    if number.chars().count() > MAX_NUMBER {
        return Err(invalid("hcn", format!("hcn is limited to {MAX_NUMBER} characters")));
    }
    Ok(number)
}
