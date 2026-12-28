//! The retail product of this server.

use abeds_auth::Secret;
use abeds_auth::client::Clients;
use abeds_booking::BookingService;
use abeds_retail::{Assistant, RetailService};
use abeds_search::SearchService;
use jiff::Timestamp;
use laravel::config::Section;
use laravel::container::singleton;
use laravel::prelude::*;

use super::bookings::is_following_up;
use super::payments;
use super::salesforce::Staff;
use crate::config::partner_api::PartnerApi;
use crate::config::payments::Payments;
use crate::config::services::AiGateway;
use crate::config::sites::Sites;

#[singleton]
async fn retail(
    search: Inject<SearchService>,
    bookings: Inject<BookingService>,
    clients: Inject<Clients>,
    cards: Section<Payments>,
    sites: Section<Sites>,
    ai: Section<AiGateway>,
    staff: Inject<Staff>,
) -> laravel::Result<RetailService> {
    let mut service = RetailService::new(search.into(), bookings.into(), Timestamp::now).with_clients(clients.into());
    if let Some(gateway) = payments::gateway(&cards)? {
        service = service.with_cards(gateway, &payments::site(&sites));
    }
    if !ai.url.is_empty() {
        let key = (!ai.key.is_empty()).then(|| Secret::new(&ai.key));
        service = service.with_assistant(Assistant::new(&ai.url, key));
    }
    service = service.with_case_site(staff.pages());
    if let Some(cases) = staff.cases()? {
        service = service.with_cases(cases);
    }
    Ok(service)
}

/// Ends the bookings of agencies that waited for the outcome of their create. It is separate from the platform's
/// follow-up, which finds that outcome: a failure there must not keep what is known from an agency.
pub async fn settle_open_bookings(config: Section<PartnerApi>, retail: Inject<RetailService>) -> laravel::Result<()> {
    if is_following_up(&config)? {
        retail.settle_open().await?;
    }
    Ok(())
}

/// Ends what is left open with the card providers: holds nobody went on with, and money that was asked for and not
/// yet taken.
pub async fn look_after_payments(config: Section<PartnerApi>, retail: Inject<RetailService>) -> laravel::Result<()> {
    if is_following_up(&config)? {
        retail.look_after_payments().await?;
    }
    Ok(())
}

/// Brings the disputes and support tickets of agencies to our staff, and the answers back.
pub async fn look_after_cases(retail: Inject<RetailService>) -> laravel::Result<()> {
    retail.look_after_cases().await
}

/// Brings to the agencies what the platform has learned since: hotels that said yes, the changes that waited for that,
/// and rooms whose cancellation an operator settled. A failure of one does not hold up the next.
pub async fn catch_up(config: Section<PartnerApi>, retail: Inject<RetailService>) -> laravel::Result<()> {
    if !is_following_up(&config)? {
        return Ok(());
    }
    let confirmed = retail.confirm_answered().await;
    let changed = retail.end_changes().await;
    let settled = retail.settle_reviews().await;
    confirmed.and(changed).and(settled)
}
