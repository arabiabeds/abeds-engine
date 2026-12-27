//! Tells the clients' own servers about their bookings.

use abeds_foundation::seal::Sealer;
use abeds_webhooks::{Network, Webhooks};
use laravel::config::Section;
use laravel::container::singleton;
use laravel::prelude::*;

use super::is_on;
use crate::config::partner_api::PartnerApi;

#[singleton]
async fn webhooks(sealer: Inject<Sealer>) -> laravel::Result<Webhooks> {
    Ok(Webhooks::new(Sealer::clone(&sealer), Network::public()))
}

/// Sends what is due, when this server is the one to do it.
pub async fn send_due(config: Section<PartnerApi>, webhooks: Inject<Webhooks>) -> laravel::Result<()> {
    if is_sending(&config)? {
        webhooks.send_due().await?;
    }
    Ok(())
}

/// Whether this server is the one that sends.
pub fn is_sending(config: &PartnerApi) -> laravel::Result<bool> {
    is_on("PARTNER_WEBHOOK_DELIVERY", &config.webhook_delivery)
}
