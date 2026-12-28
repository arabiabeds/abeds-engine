//! The bookings of an API client, for the agency that is linked to it.
//!
//! A customer can book through the partner API and have an agency on the retail site too. An operator links the two, and
//! then whoever may see all bookings of that agency sees those of the client here as well, and may do with them what the
//! client could.
//!
//! ```text
//! access ──> page        a booking as the agency reads it
//!        ├─> summary     the sums of a period, here and in the reports
//!        ├─> actions     cancel, and ask the hotel for something
//!        └─> change      book the new stay on the site, then cancel the old booking
//! ```
//!
//! They stay the client's bookings: its price, its currency and its terms, without our markup, without the hours an
//! agency has less, and without a row in the ledger. What is done to them the client hears of like of anything we do,
//! by its events.
//!
//! Whoever has no client reads "not found" everywhere. "Forbidden" would tell an agency that others have this.

mod actions;
mod change;
mod page;
mod summary;

use abeds_auth::retail::{Permission, RetailPrincipal};
use abeds_booking::{Buyer, Itinerary};
use abeds_db::bookings::{self, Booking, Filter, Order};
use abeds_db::retail_bookings::{self, CANCELLED, CONFIRMED, ON_REQUEST, RetailBooking};
use abeds_db::{Error, Result, retail_agencies};
use abeds_foundation::error::{ApiError, Code};
use abeds_search::paging;
use abeds_sessionlog::Recorder;
use serde::Serialize;

pub use self::actions::{ApiCancelTerms, ApiCancelled, ApiChangeRequests, ApiRoomLine, ApiRoomTerms};
pub use self::change::ApiChange;
pub(crate) use self::page::nights;
pub use self::page::{ApiBooking, ApiGuest, ApiRoom};
pub use self::summary::{ApiCounts, ApiSummary, ApiTotal};
use crate::documents::{Document, agency_of};
use crate::input::invalid;
use crate::reports::check_day;
use crate::wording::{language_of, spoken_by};
use crate::{RetailService, no_such, refused};

/// In bytes. A longer text is no itinerary, and nobody is asked about it.
const MAX_ITINERARY: usize = 64;

/// The client whose bookings somebody may see. Only [`RetailService::client_of`] makes one, so whoever has it was
/// checked.
#[derive(Clone, Debug)]
pub struct ApiAccess {
    client_id: i64,
    /// The API key the bookings belong to. Empty while the client has none.
    key: String,
    has_live_key: bool,
}

/// What the site has to know before it offers these pages.
#[derive(Debug, Serialize)]
pub struct ApiAvailability {
    pub available: bool,
    /// Without a live key the client can have no bookings yet.
    pub has_live_key: bool,
}

/// Which bookings are listed, as the address says it. An empty field leaves its part open.
#[derive(Clone, Debug, Default)]
pub struct ApiBookingList {
    pub status: String,
    /// The first and the last day of arrival, `YYYY-MM-DD`.
    pub from: String,
    pub to: String,
    pub itinerary_id: String,
    pub client_reference: String,
    pub email: String,
    pub sort: String,
    pub limit: i64,
    pub offset: i64,
}

impl RetailService {
    /// The link is read each time, so an operator who takes it away or suspends the client ends this at once.
    async fn client_of(&self, who: &RetailPrincipal) -> Result<Option<ApiAccess>> {
        if who.user.agency_parent_id.is_some() || !who.can(Permission::ViewAllBookings) {
            return Ok(None);
        }
        let client = retail_agencies::linked_client(who.user.agency_id).await?;
        let Some(client) = client.filter(|client| client.is_active) else {
            return Ok(None);
        };
        Ok(Some(ApiAccess {
            client_id: client.id,
            has_live_key: self.has_live_key(&client.key),
            key: client.key,
        }))
    }

    /// `None` for whoever has no such pages. Those of the agency itself work without them, so an error is `None` too.
    pub async fn api_availability(&self, who: &RetailPrincipal) -> Option<ApiAvailability> {
        let access = self.client_of(who).await.unwrap_or_else(|error| {
            tracing::error!(%error, "nobody knows whether an agency has a client");
            None
        });
        access.map(|access| ApiAvailability {
            available: true,
            has_live_key: access.has_live_key,
        })
    }

    pub async fn api_bookings(&self, who: &RetailPrincipal, list: &ApiBookingList) -> Result<(u64, Vec<ApiBooking>)> {
        let access = self.client_of(who).await?.ok_or_else(|| no_such("endpoint"))?;
        let status = match &*list.status {
            "" => "",
            status => platform_status(status).ok_or_else(|| {
                let message = "status must be confirmed, on_request or cancelled";
                invalid("status", message)
            })?,
        };
        check_day("from", &list.from)?;
        check_day("to", &list.to)?;
        let order = match &*list.sort {
            "" | "created_desc" => Order::Newest,
            "created_asc" => Order::Oldest,
            "checkin_asc" => Order::Arrival,
            _ => {
                let message = "sort must be created_desc, created_asc or checkin_asc";
                return Err(invalid("sort", message));
            }
        };
        if access.key.is_empty() {
            return Ok((0, Vec::new()));
        }
        let (limit, offset) = (
            paging::limit(list.limit),
            paging::offset(list.offset, "").map_err(refused)?,
        );
        let filter = Filter {
            client_id: Some(&access.key),
            status,
            itinerary_id: &list.itinerary_id,
            client_reference: &list.client_reference,
            email: &list.email,
            checkin_from: &list.from,
            checkin_to: &list.to,
            ..Filter::default()
        };
        let total = bookings::count(&filter).await?;
        let found = bookings::page(&filter, order, offset as u64, limit as u64).await?;
        let found = found.into_iter().map(|booking| self.api_page(who, booking));
        Ok((total, found.collect()))
    }

    pub async fn api_booking(&self, who: &RetailPrincipal, itinerary_id: &str) -> Result<ApiBooking> {
        let Itinerary { booking, links, .. } = self.reach_api_booking(who, itinerary_id).await?.1;
        Ok(ApiBooking {
            replaces: links.replaces,
            replaced_by: links.replaced_by,
            ..self.api_page_in_full(who, booking)
        })
    }

    /// The voucher for the guest. It never has a price on it: that one is between us and the client.
    pub async fn api_voucher(
        &self,
        who: &RetailPrincipal,
        itinerary_id: &str,
        language: &str,
        with_price: bool,
    ) -> Result<Document> {
        let platform = self.reach_api_booking(who, itinerary_id).await?.1.booking;
        if with_price {
            return Err(invalid("price", "an API booking's voucher carries no price"));
        }
        let Some(status) = retail_status(&platform.status) else {
            let message = "a voucher exists only for a booking the supplier accepted";
            return Err(refused(ApiError::conflict(message)));
        };
        let agency = agency_of(who.user.agency_id).await;
        let language = language_of(language, spoken_by(agency.as_ref()), who.language());
        let booking = as_agency_booking(who, &platform, status);
        let setup = self.search.setup();
        let taxes = page::taxes_of(&setup.tax_labels, &platform);
        let voucher = self.voucher_with(
            &booking,
            Some(&platform),
            taxes.as_ref(),
            agency.as_ref(),
            language,
            false,
        );
        Ok(voucher.await)
    }

    /// Whoever may do something with one of these bookings. It comes before anything else of the request is looked at.
    pub async fn api_access(
        &self,
        who: &RetailPrincipal,
        itinerary_id: &str,
        permission: Permission,
    ) -> Result<ApiAccess> {
        if !who.can(permission) {
            return Err(no_such("booking"));
        }
        Ok(self.reach_api_booking(who, itinerary_id).await?.0)
    }

    async fn reach_api_booking(&self, who: &RetailPrincipal, itinerary_id: &str) -> Result<(ApiAccess, Itinerary)> {
        let access = self.client_of(who).await?;
        let access = access.filter(|access| !access.key.is_empty() && is_itinerary(itinerary_id));
        let access = access.ok_or_else(|| no_such("booking"))?;
        let itinerary = self.bookings.get(&access.reader(), itinerary_id).await;
        Ok((access, itinerary.map_err(hidden)?))
    }
}

impl ApiAccess {
    /// Reads as the client.
    fn reader(&self) -> Buyer {
        Buyer::client(self.key.clone(), None, None)
    }

    /// Acts as the client. Our records name the person.
    fn stand_in(&self, who: &RetailPrincipal, recorder: Option<Recorder>) -> Buyer {
        let person = format!("{} (retail user {})", who.user.email, who.user.id);
        Buyer::client(self.key.clone(), Some(person), recorder)
    }
}

/// The status as the retail site calls it. `None` for a booking no supplier has accepted.
pub(crate) fn retail_status(platform: &str) -> Option<&'static str> {
    match platform {
        "CONFIRMED" => Some(CONFIRMED),
        "PENDING" => Some(ON_REQUEST),
        "CANCELLED" => Some(CANCELLED),
        _ => None,
    }
}

fn platform_status(retail: &str) -> Option<&'static str> {
    match retail {
        CONFIRMED => Some("CONFIRMED"),
        ON_REQUEST => Some("PENDING"),
        CANCELLED => Some("CANCELLED"),
        _ => None,
    }
}

fn is_itinerary(id: &str) -> bool {
    let is_odd = |letter: char| letter.is_whitespace() || letter.is_control();
    !id.is_empty() && id.len() <= MAX_ITINERARY && !id.contains(is_odd)
}

/// A booking of somebody else reads like one that does not exist, in the words of this site.
fn hidden(error: ApiError) -> Error {
    if error.code == Code::NotFound {
        return no_such("booking");
    }
    refused(error)
}

/// What the voucher has to know, as if the agency had made the booking.
fn as_agency_booking(who: &RetailPrincipal, booking: &Booking, status: &str) -> RetailBooking {
    let rooms = booking.rooms.iter().map(|room| retail_bookings::Room {
        room_index: room.room_index,
        room_name: room.room_name.clone(),
        board_type: room.board_type.clone(),
        adults: room.adults,
        children_ages: room.children_ages.clone(),
        status: page::room_status(room).to_owned(),
        ..Default::default()
    });
    RetailBooking {
        itinerary_id: Some(booking.itinerary_id.clone()),
        agency_id: who.user.agency_id,
        agency_name: who.user.agency_name.clone(),
        status: status.to_owned(),
        property_id: booking.property_id.clone(),
        hotel_name: booking.property_name.clone(),
        room_name: booking.room_name.clone(),
        board_type: page::board_of(booking).to_owned(),
        checkin: booking.checkin,
        checkout: booking.checkout,
        nights: nights(booking.checkin, booking.checkout),
        adults: page::adults_of(booking).try_into().unwrap_or_default(),
        guest_first_name: booking.guest_first_name.clone(),
        guest_last_name: booking.guest_last_name.clone(),
        special_requests: booking.special_instructions.clone(),
        currency: booking.currency.clone(),
        sale_total: booking.total,
        refundability: page::refundability_of(booking).as_str().to_owned(),
        agency_deadline: page::deadline_of(booking),
        rooms: rooms.collect(),
        ..Default::default()
    }
}
