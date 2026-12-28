//! What an agency booked on the site.
//!
//! ```text
//! create     a quote becomes a booking, charged to the whole chain
//! outcome    a booking that nobody has an answer for yet gets its end
//! change     another stay is booked, and the old one is cancelled once that is confirmed
//! cancel     the agency, or one of our operators, gives a booking or some of its rooms back
//! page       a booking as one user may see it
//! rooms      the figures of the rooms that are left
//! ```
//!
//! There are two rows for a booking: ours, with the prices and the terms of every agency, and the platform's, which
//! knows the supplier. The platform's is the truth about whether a room is booked.

mod cancel;
mod change;
mod create;
mod outcome;
mod page;
pub(crate) mod rooms;

use abeds_auth::retail::{Permission, RetailPrincipal};
use abeds_booking::{Buyer, GuestChange, UpdateRequest};
use abeds_db::Result;
use abeds_db::bookings::is_unreadable_date;
use abeds_db::retail_bookings::{self, Filter, Order, RetailBooking};
use abeds_foundation::error::ApiError;
use abeds_sessionlog::{Recorder, Relation};

pub use self::cancel::{CancelPage, CancelRequest, CancelledByRoom, Remaining, RoomLine, Settlement};
pub use self::change::{ChangePage, NewStay};
pub(crate) use self::change::{message_of, still_active};
pub(crate) use self::create::{CardPurchase, Purchase, special_requests};
pub use self::create::{LeadGuest, NewBooking};
pub use self::page::{BookedRoom, BookingPage, ChainLevel};
pub(crate) use self::page::{has_documents, platform_booking};
use crate::input::invalid;
use crate::{RetailService, lacks, no_such, reach, refused, require};

/// Which bookings are listed, as the address says it. An empty field, or a zero, leaves its part open.
#[derive(Clone, Debug, Default)]
pub struct BookingList {
    pub status: String,
    pub text: String,
    pub from: String,
    pub to: String,
    pub agency_id: i64,
    pub sort: String,
    pub limit: i64,
    pub offset: i64,
}

impl BookingList {
    /// The bookings of it that the user may see.
    pub(crate) async fn filter(&self, who: &RetailPrincipal) -> Result<Filter<'_>> {
        let sees_all = may_view(who)?;
        let agency_id = Some(self.agency_id).filter(|id| *id > 0);
        if let Some(agency_id) = agency_id {
            reach(who, agency_id).await?;
        }
        Ok(Filter {
            above: who.user.agency_id,
            agency_id,
            user_id: (!sees_all).then_some(who.user.id),
            status: &self.status,
            text: &self.text,
            from: &self.from,
            to: &self.to,
            ..Filter::default()
        })
    }
}

impl RetailService {
    /// The bookings of the user's agency and of those below it, and how many there are on all pages.
    pub async fn bookings(&self, who: &RetailPrincipal, list: &BookingList) -> Result<(u64, Vec<BookingPage>)> {
        may_view(who)?;
        let order = match &*list.sort {
            "" | "created_desc" => Order::Newest,
            "checkin_asc" => Order::Arrival,
            _ => return Err(invalid("sort", "sort must be created_desc or checkin_asc")),
        };
        let filter = list.filter(who).await?;
        let page = retail_bookings::page(&filter, order, list.limit, list.offset).await;
        let (total, bookings) = page.map_err(|error| {
            if is_unreadable_date(&error) {
                return refused(ApiError::invalid("from and to must be dates (YYYY-MM-DD)"));
            }
            error
        })?;
        let mut pages: Vec<BookingPage> = bookings
            .into_iter()
            .map(|booking| BookingPage::of(who, booking))
            .collect();
        page::add_invoices(&mut pages).await;
        Ok((total, pages))
    }

    /// One booking, with what only the platform knows of it. One that waits for its outcome gets it here when there is
    /// one.
    pub async fn booking(&self, who: &RetailPrincipal, id: i64) -> Result<BookingPage> {
        let booking = reach_booking(who, id).await?;
        let booking = self.settle(booking).await?;
        Ok(self.page(who, booking).await)
    }

    /// What the agent reads of a booking that was just made.
    pub(crate) async fn booked_page(&self, who: &RetailPrincipal, id: i64) -> Result<BookingPage> {
        let booking = reach_booking(who, id).await?;
        Ok(self.page(who, booking).await)
    }

    /// Corrects who the booking is for. The platform decides whether its supplier lets us.
    pub async fn update_guest(
        &self,
        who: &RetailPrincipal,
        recorder: Option<Recorder>,
        id: i64,
        guest: LeadGuest,
    ) -> Result<BookingPage> {
        require(who, Permission::Modify)?;
        let booking = reach_booking(who, id).await?;
        let Some(itinerary_id) = booking.itinerary_id.as_deref().filter(|_| booking.is_live()) else {
            let message = "this booking cannot be changed in its current state";
            return Err(refused(ApiError::conflict(message)));
        };
        let guest = guest.checked()?;
        if let Some(recorder) = &recorder {
            recorder.link(itinerary_id, Relation::Touched).await;
        }
        let change = GuestChange {
            first_name: Some(guest.first_name.clone()),
            last_name: Some(guest.last_name.clone()),
            email: Some(guest.email.clone()),
            phone: Some(guest.phone.clone()),
        };
        let request = UpdateRequest {
            guest: Some(change),
            special_instructions: None,
        };
        let buyer = Buyer::agency(tenant_of(&booking), recorder);
        let updated = self.bookings.update(&buyer, itinerary_id, request).await;
        updated.map_err(refused)?;
        let LeadGuest {
            first_name,
            last_name,
            email,
            phone,
        } = &guest;
        let written = retail_bookings::write_guest(id, first_name, last_name, email, phone).await;
        if let Err(error) = written {
            tracing::error!(%error, id, "a guest was changed at the platform and not in the agency's booking");
        }
        self.booking(who, id).await
    }
}

/// Whether the user sees every booking of the agency, or only their own.
fn may_view(who: &RetailPrincipal) -> Result<bool> {
    let sees_all = who.can(Permission::ViewAllBookings);
    if sees_all || who.can(Permission::ViewOwnBookings) {
        Ok(sees_all)
    } else {
        Err(lacks(Permission::ViewOwnBookings))
    }
}

/// A booking the user may see. Any other is answered like one that does not exist.
pub(crate) async fn reach_booking(who: &RetailPrincipal, id: i64) -> Result<RetailBooking> {
    let sees_all = may_view(who)?;
    let booking = retail_bookings::find_below(who.user.agency_id, id).await?;
    let booking = booking.filter(|booking| sees_all || booking.user_id == who.user.id);
    booking.ok_or_else(|| no_such("booking"))
}

/// The client that owns the booking at the platform: its agency, whoever looks at it.
fn tenant_of(booking: &RetailBooking) -> String {
    abeds_auth::retail::commerce_tenant(booking.agency_id)
}
