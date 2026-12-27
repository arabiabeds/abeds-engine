//! Wishes that a supplier was asked by e-mail. Its answer comes to our operations, and an operator settles the wish.

use std::sync::Arc;

use abeds_db::bookings;
use abeds_db::change_requests::{self, Queued, Settlement};
use abeds_foundation::error::ApiError;
use laravel::db;

use super::Listed;
use crate::booked::not_found;
use crate::change_request::{FINALIZED, IN_PROGRESS, REJECTED, check_text, contact_of, is_kept};
use crate::failure::failed;
use crate::stay::invalid;
use crate::{BookingService, to_the_end};

impl BookingService {
    /// The wishes with this status, or all for an empty one. Those in progress come in the order in which they wait, and
    /// anything else with the newest first.
    pub async fn queued_requests(&self, status: &str, offset: i64, limit: i64) -> Result<Listed<Queued>, ApiError> {
        if !["", IN_PROGRESS, FINALIZED, REJECTED].contains(&status) {
            return Err(invalid("status", "status must be in_progress, finalized or rejected"));
        }
        let failed = |error| failed("change requests could not be listed", &error);
        Ok(Listed {
            total: change_requests::count(status).await.map_err(failed)?,
            rows: change_requests::page(status, offset, limit).await.map_err(failed)?,
        })
    }

    /// Writes down what the supplier answered, once. What it has changed is changed on the booking too, and the client is
    /// told. The client also reads the note.
    pub async fn settle_request(&self, id: &str, status: &str, note: &str, operator: &str) -> Result<Queued, ApiError> {
        if ![FINALIZED, REJECTED].contains(&status) {
            return Err(invalid("status", "status must be finalized or rejected"));
        }
        let note = note.trim();
        check_text("note", note)?;
        let settlement = Settlement {
            status,
            note,
            by: operator,
            channel: None,
        };
        let settled = db::transaction(async |tx| {
            let Some(request) = change_requests::settle(tx, id, &settlement).await? else {
                return Ok(false);
            };
            if status == FINALIZED && is_kept(&request) {
                self.apply(tx, &request).await?;
            }
            self.tell_request(tx, &request).await?;
            Ok::<_, laravel::Error>(true)
        });
        let settled = settled
            .await
            .map_err(|error| failed("change request could not be resolved", &error))?;
        let request = queued(id).await?;
        match settled {
            true => Ok(request),
            false => {
                let message = format!("change request {id} is already {}", request.status);
                Err(ApiError::conflict(message))
            }
        }
    }

    /// Writes to the supplier once more, and gives the wish with what became of that. It is the way out when the first
    /// letter did not arrive.
    pub async fn ask_supplier_again(self: &Arc<Self>, id: &str) -> Result<Queued, ApiError> {
        let waiting = queued(id).await?;
        if waiting.status != IN_PROGRESS {
            let message = format!(
                "change request {id} is already {}; there is nothing to send",
                waiting.status
            );
            return Err(ApiError::conflict(message));
        }
        let failed = |error| failed("the booking of the change request could not be read", &error);
        let itinerary_id = &waiting.itinerary_id;
        let booking = bookings::find(itinerary_id, None).await.map_err(failed)?;
        let booking = booking.ok_or_else(|| not_found(itinerary_id))?;
        let request = change_requests::find(id, itinerary_id, None).await.map_err(failed)?;
        let request = request.ok_or_else(|| no_such_request(id))?;
        let service = Arc::clone(self);
        // Once the letter is on its way, it has to be written down even when the operator closes the page.
        to_the_end(async move {
            let contact = contact_of(&booking).await;
            service.write_to_supplier(&request, &booking, &contact).await;
            Ok(())
        })
        .await?;
        queued(id).await
    }
}

async fn queued(id: &str) -> Result<Queued, ApiError> {
    let request = change_requests::queued(id).await;
    let request = request.map_err(|error| failed("change request lookup failed", &error))?;
    request.ok_or_else(|| no_such_request(id))
}

fn no_such_request(id: &str) -> ApiError {
    ApiError::not_found(format!("no such change request: {id}"))
}
