//! What a client is told about its bookings on its own server.

use abeds_db::bookings::{self, Booking};
use abeds_db::change_requests::ChangeRequest;
use abeds_db::partner_events::{self, Event};
use abeds_foundation::json;
use laravel::db::Transaction;
use serde::Serialize;
use serde_json::value::RawValue;

use crate::BookingService;

/// The rooms that were just cancelled, next to the booking they belong to.
#[derive(Debug, PartialEq, Serialize)]
pub(crate) struct RoomsGone {
    /// In ascending order.
    pub room_indexes: Vec<i64>,
    pub refund_amount: f64,
    pub penalty_amount: f64,
    pub currency: String,
}

impl BookingService {
    /// Queues an event with the booking as it is now, in the transaction that changed it.
    pub(crate) async fn tell(&self, tx: &mut Transaction<'_>, kind: &str, booking: &Booking) -> laravel::Result<()> {
        self.queue(tx, kind, booking, None).await
    }

    /// Like [`tell`](Self::tell), with the booking as this transaction has left it.
    pub(crate) async fn tell_now(
        &self,
        tx: &mut Transaction<'_>,
        kind: &str,
        itinerary_id: &str,
    ) -> laravel::Result<()> {
        match bookings::find(itinerary_id, None).await? {
            Some(booking) => self.tell(tx, kind, &booking).await,
            None => Ok(()),
        }
    }

    /// Tells about a cancellation in the transaction it was written in: `booking.cancelled` when the booking
    /// ended with it, else `booking.rooms_cancelled` for the rooms that are gone. `before` is the booking as
    /// it was under the lock.
    pub(crate) async fn tell_cancelled(
        &self,
        tx: &mut Transaction<'_>,
        before: &Booking,
        gone: Option<&RoomsGone>,
    ) -> laravel::Result<()> {
        let Some(booking) = bookings::find(&before.itinerary_id, None).await? else {
            return Ok(());
        };
        if booking.is_cancelled() {
            return match before.is_cancelled() {
                true => Ok(()),
                false => self.tell(tx, "booking.cancelled", &booking).await,
            };
        }
        match gone {
            Some(gone) => self.queue(tx, "booking.rooms_cancelled", &booking, Some(gone)).await,
            None => Ok(()),
        }
    }

    /// Tells the client who asked for a change how that stands.
    pub(crate) async fn tell_request(&self, tx: &mut Transaction<'_>, request: &ChangeRequest) -> laravel::Result<()> {
        let event = Event {
            client_id: &request.client_id,
            kind: "booking.change_request.updated",
            itinerary_id: &request.itinerary_id,
            booking_id: &request.booking_id,
        };
        // An operator's request has no client.
        if request.client_id.is_empty() || !partner_events::is_wanted(tx, &event).await? {
            return Ok(());
        }
        partner_events::queue(tx, &event, &(self.partner_view.change_request)(request)).await?;
        Ok(())
    }

    /// A booking without a client has nobody to tell.
    async fn queue(
        &self,
        tx: &mut Transaction<'_>,
        kind: &str,
        booking: &Booking,
        gone: Option<&RoomsGone>,
    ) -> laravel::Result<()> {
        let Some(client_id) = &booking.client_id else {
            return Ok(());
        };
        let event = Event {
            client_id,
            kind,
            itinerary_id: &booking.itinerary_id,
            booking_id: &booking.booking_id,
        };
        if !partner_events::is_wanted(tx, &event).await? {
            return Ok(());
        }
        let mut data = (self.partner_view.booking)(booking);
        if let Some(gone) = gone {
            data = with_rooms_gone(&data, gone)?;
        }
        partner_events::queue(tx, &event, &data).await?;
        Ok(())
    }
}

/// The booking with one field more. It is added to the text, because reading the document and writing it
/// again could change how its numbers are written.
fn with_rooms_gone(booking: &RawValue, gone: &RoomsGone) -> laravel::Result<Box<RawValue>> {
    let fields = booking.get().strip_suffix('}').unwrap_or_default();
    let gone = json::to_raw(gone)?;
    Ok(RawValue::from_string(format!(
        "{fields},\"room_cancellation\":{gone}}}"
    ))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rooms_are_added_to_the_booking() {
        let booking = RawValue::from_string(r#"{"total_amount":10,"guest":{"title":""}}"#.to_owned()).unwrap();
        let gone = RoomsGone {
            room_indexes: vec![0, 2],
            refund_amount: 5.5,
            penalty_amount: 0.0,
            currency: "USD".to_owned(),
        };
        assert_eq!(
            with_rooms_gone(&booking, &gone).unwrap().get(),
            r#"{"total_amount":10,"guest":{"title":""},"room_cancellation":{"room_indexes":[0,2],"refund_amount":5.5,"penalty_amount":0,"currency":"USD"}}"#
        );
    }
}
