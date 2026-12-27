//! An agency moves a booking of its API client to another stay.
//!
//! ```text
//! quote of the site ──> new booking of the agency ──> confirmed ──> the client's booking is cancelled
//!                              │
//!                              ├──> on request, or no answer yet ──> both stay; the platform's pass goes on
//!                              └──> refused ──> the client's booking is as it was
//! ```
//!
//! The new stay is an ordinary booking of the agency: at its own price, on its own credit and by its own terms. The
//! client reads only that its booking was cancelled. The platform writes the change down, so that the client
//! cannot change the same booking meanwhile, and so that it is ended when the hotel answers later or this server stops.
//!
//! Nothing is ever taken back. When the old booking cannot be cancelled the guest has two, and our operations settle it.

use std::sync::Arc;

use abeds_auth::retail::{Permission, RetailPrincipal};
use abeds_booking::{LinkedEnding, LinkedStay, rooms_left};
use abeds_db::bookings::Booking;
use abeds_db::retail_bookings::{self, CONFIRMED, PENDING};
use abeds_db::{Error, Result};
use abeds_foundation::error::{ApiError, Code};
use abeds_sessionlog::{Kind, Recorder, Relation};
use jiff::tz::TimeZone;
use serde::Serialize;
use serde_json::json;

use super::page::is_live;
use super::{ApiAccess, ApiCancelled, hidden, retail_status};
use crate::bookings::{BookingPage, LeadGuest, NewBooking, NewStay, message_of, still_active};
use crate::input::invalid;
use crate::letters::{News, tell};
use crate::wording::itinerary_of;
use crate::{RetailService, refused, require};

#[derive(Debug, Serialize)]
pub struct ApiChange {
    /// The new one, on the site.
    pub booking: BookingPage,
    /// How the client's booking was cancelled. `None` while it is not, and then the warning says what comes next.
    pub previous: Option<ApiCancelled>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub warning: String,
}

impl RetailService {
    /// Books a quote in place of a booking of the client, for the same guest. It runs to its end, also when the agent
    /// closes the page.
    pub async fn api_change(
        self: &Arc<Self>,
        who: &RetailPrincipal,
        recorder: Option<Recorder>,
        access: ApiAccess,
        itinerary_id: &str,
        new: NewStay,
    ) -> Result<ApiChange> {
        require(who, Permission::Book)?;
        require(who, Permission::PayWithCredit)?;
        let quote_id = new.quote_id.trim();
        if quote_id.is_empty() {
            let message = "quote_id is required: search and quote the new stay first";
            return Err(invalid("quote_id", message));
        }
        let old = self.bookings.get(&access.reader(), itinerary_id).await;
        let old = old.map_err(hidden)?.booking;
        self.can_be_changed(&old)?;
        let guest = LeadGuest {
            first_name: old.guest_first_name.clone(),
            last_name: old.guest_last_name.clone(),
            email: old.guest_email.clone(),
            phone: old.guest_phone.clone(),
        };
        let new = NewBooking {
            quote_id: quote_id.to_owned(),
            guest: guest.checked()?,
            special_requests: new.special_requests.unwrap_or_else(|| old.special_instructions.clone()),
            payment_method: String::new(),
        };

        let (service, agent) = (Arc::clone(self), who.clone());
        let work = async move { service.move_from_client(&agent, recorder, access, old, new).await };
        let (id, previous, warning) = abeds_db::to_the_end(work).await??;
        Ok(ApiChange {
            booking: self.booked_page(who, id).await?,
            previous,
            warning,
        })
    }

    fn can_be_changed(&self, old: &Booking) -> Result<()> {
        let itinerary_id = &old.itinerary_id;
        if !is_live(old) {
            let status = retail_status(&old.status).map_or_else(|| old.status.to_lowercase(), str::to_owned);
            let message = format!(
                "API booking {itinerary_id} is {status}; only a confirmed or on-request booking can be changed"
            );
            return Err(refused(ApiError::conflict(message)));
        }
        if (self.clock)().to_zoned_datetime(TimeZone::UTC).date() > old.checkout {
            let message = "the stay has ended; this booking can no longer be changed";
            return Err(refused(
                ApiError::new(Code::RuleViolation, message).with_field("itinerary_id"),
            ));
        }
        Ok(())
    }

    /// Returns the new booking, what became of the old one, and a warning when that is not cancelled.
    async fn move_from_client(
        &self,
        who: &RetailPrincipal,
        recorder: Option<Recorder>,
        access: ApiAccess,
        old: Booking,
        new: NewBooking,
    ) -> Result<(i64, Option<ApiCancelled>, String)> {
        let buyer = access.stand_in(who, recorder.clone());
        let old_itinerary = &old.itinerary_id;
        let change_id = self.bookings.begin_linked_change(&buyer, &old).await.map_err(refused)?;
        let booked = async {
            let mut purchase = self.purchase(who, new, None)?;
            purchase.is_change = true;
            let id = self.reserve(who, &purchase).await?;
            self.carry_out(who, recorder.clone(), id, purchase).await?;
            Ok::<i64, Error>(id)
        };
        let id = match booked.await {
            Ok(id) => id,
            Err(error) => {
                self.bookings.fail_linked_change(&change_id, &message_of(&error)).await;
                tracing::warn!(%error, change_id, old_itinerary, "a new stay was not booked; the client's booking is as it was");
                return Err(error);
            }
        };

        // From here on there is a new booking, whether or not it can be read.
        let new = retail_bookings::find(id).await.unwrap_or_else(|error| {
            tracing::error!(%error, id, "a new booking cannot be read");
            None
        });
        let new = new.unwrap_or_default();
        let new_itinerary = itinerary_of(&new);
        if let Some(recorder) = &recorder {
            recorder.link(old_itinerary, Relation::Touched).await;
            recorder.set_kind(Kind::Change).await;
            let summary = [
                ("api_client_id", json!(access.client_id)),
                ("change_id", json!(change_id)),
                ("old_itinerary_id", json!(old_itinerary)),
                ("new_itinerary_id", json!(new_itinerary)),
            ];
            let summary = summary.map(|(name, value)| (name.to_owned(), value));
            recorder.summarize(summary.into_iter().collect()).await;
        }
        let stay = LinkedStay {
            itinerary_id: new_itinerary,
            total: new.net_total,
            currency: &new.currency,
        };
        let (previous, ending, warning) = if new_itinerary.is_empty() {
            let why = "the new booking's itinerary was not recorded; the API booking was not cancelled";
            let warning = format!(
                "the new booking was made but booking {old_itinerary} was not cancelled; ArabiaBeds operations will settle \
                 it -- do not cancel it or book the stay again"
            );
            (None, LinkedEnding::OldKept(why.to_owned()), warning)
        } else if new.status != CONFIRMED {
            let warning = still_active(new.status == PENDING, old_itinerary);
            (None, LinkedEnding::Waits, warning)
        } else {
            // Rooms that were cancelled before keep the refund they had.
            let rooms = rooms_left(&old);
            let reason = format!("changed to booking {new_itinerary}");
            let cancelled = self.bookings.cancel(&buyer, old_itinerary, &rooms, &reason).await;
            access.log(who, "change", old_itinerary, cancelled.as_ref().err());
            match cancelled {
                Ok(cancelled) => {
                    let replaced = old_itinerary.clone();
                    tell(id, News::Changed { replaced });
                    let ending = LinkedEnding::Completed(cancelled.refund);
                    (Some(cancelled.into()), ending, String::new())
                }
                Err(refusal) => {
                    tell(id, News::Made);
                    let why = message_of(&hidden(refusal));
                    let warning = format!(
                        "the new booking was made but booking {old_itinerary} could not be cancelled ({why}); ArabiaBeds \
                         operations will settle it -- do not cancel it or book the stay again"
                    );
                    (None, LinkedEnding::OldKept(why), warning)
                }
            }
        };
        self.bookings.end_linked_change(&change_id, &old, stay, &ending).await;
        Ok((id, previous, warning))
    }
}
