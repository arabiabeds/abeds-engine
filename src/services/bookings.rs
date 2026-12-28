//! The bookings of this server, and the work on them that no request carries.

use std::sync::Arc;

use abeds_booking::BookingService;
use abeds_foundation::seal::Sealer;
use abeds_partner_api::booking::PARTNER_VIEW;
use abeds_search::SearchService;
use laravel::config::Section;
use laravel::container::singleton;
use laravel::prelude::*;

use super::is_on;
use super::salesforce::Staff;
use super::session_log::SessionLog;
use crate::config::partner_api::PartnerApi;

#[singleton]
async fn bookings(
    config: Section<PartnerApi>,
    search: Inject<SearchService>,
    sealer: Inject<Sealer>,
    staff: Inject<Staff>,
) -> laravel::Result<BookingService> {
    let mut bookings = BookingService::new(search.into(), Sealer::clone(&sealer), PARTNER_VIEW);
    bookings.guards_changes = config.guards_changes;
    bookings.operations_mail = addresses(&config.change_request_email);
    bookings.price_dispute_mail = addresses(&config.price_dispute_email);
    bookings.escalations = staff.escalations();
    Ok(bookings)
}

fn addresses(list: &str) -> Vec<String> {
    let addresses = list.split(',').map(str::trim).filter(|address| !address.is_empty());
    addresses.map(str::to_owned).collect()
}

/// Asks the suppliers about the creates whose answer never came.
pub async fn follow_up_open(
    config: Section<PartnerApi>,
    bookings: Inject<BookingService>,
    log: Inject<SessionLog>,
) -> laravel::Result<()> {
    if is_following_up(&config)? {
        bookings.follow_up_open(log.0.as_ref()).await?;
    }
    Ok(())
}

/// Checks failed creates, then the changes that wait for a hotel. A failure of the first does not hold up the
/// second.
pub async fn follow_up_rest(config: Section<PartnerApi>, bookings: Inject<BookingService>) -> laravel::Result<()> {
    if !is_following_up(&config)? {
        return Ok(());
    }
    let bookings: Arc<BookingService> = bookings.into();
    let checked = bookings.follow_up_failed().await;
    let settled = bookings.settle_changes().await;
    checked.and(settled)
}

/// Tells Salesforce what our operations have to settle with suppliers. It is separate from the follow-up, which must not
/// wait for a slow Salesforce.
pub async fn escalate(config: Section<PartnerApi>, bookings: Inject<BookingService>) -> laravel::Result<()> {
    if is_following_up(&config)? {
        bookings.escalate().await?;
    }
    Ok(())
}

/// Whether this server is the one to look after what no request finishes.
pub fn is_following_up(config: &PartnerApi) -> laravel::Result<bool> {
    is_on("BOOKING_RECONCILE", &config.follow_up)
}
