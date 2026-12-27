//! Who brings to our staff what only people can settle, by the settings.
//!
//! What agencies bring has a switch of its own. When it is on and we cannot sign in, the start stops: otherwise agencies
//! would wait for an answer to something nobody has read. What our operations have to settle with suppliers goes there
//! whenever this server looks after the bookings, and waits in the database when Salesforce is not set up.

use std::sync::Arc;

use abeds_booking::Escalations;
use abeds_retail::{CaseOwners, Cases};
use abeds_salesforce::{Account, Credentials, Salesforce};
use laravel::config::Section;
use laravel::container::singleton;
use laravel::{Error, Result};

use super::is_on;
use crate::config::salesforce::Salesforce as Settings;

/// The part of Salesforce that this server works with.
pub struct Staff {
    settings: Settings,
    /// `None` when the settings do not say how to sign in.
    salesforce: Option<Arc<Salesforce>>,
}

/// Fails when the key of our account is none.
#[singleton]
async fn staff(settings: Section<Settings>) -> Result<Staff> {
    let salesforce = account(&settings).map(Salesforce::new).transpose()?;
    Ok(Staff {
        settings: Settings::clone(&settings),
        salesforce: salesforce.map(Arc::new),
    })
}

fn account(settings: &Settings) -> Option<Account> {
    let text = |setting: &str| setting.trim().to_owned();
    let has_key = !settings.private_key.trim().is_empty();
    let has_password = !settings.client_secret.trim().is_empty() && !settings.password.trim().is_empty();
    let needed = [&settings.address, &settings.client_id, &settings.username];
    let is_complete = needed.iter().all(|setting| !setting.trim().is_empty()) && (has_key || has_password);
    is_complete.then(|| Account {
        address: text(&settings.address),
        login: text(&settings.login),
        client_id: text(&settings.client_id),
        username: text(&settings.username),
        credentials: if has_key {
            Credentials::Key(settings.private_key.clone())
        } else {
            Credentials::Password {
                client_secret: text(&settings.client_secret),
                password: text(&settings.password),
            }
        },
        version: text(&settings.version),
    })
}

impl Staff {
    pub fn is_connected(&self) -> bool {
        self.salesforce.is_some()
    }

    /// What agencies bring. `None` when it is not this server's work.
    pub fn cases(&self) -> Result<Option<Cases>> {
        if !is_on("RETAIL_CASES", &self.settings.retail_cases)? {
            return Ok(None);
        }
        let Some(salesforce) = &self.salesforce else {
            return Err(Error::msg(
                "RETAIL_CASES=on needs SF_INSTANCE_URL, SF_CLIENT_ID and SF_USERNAME, and either SF_PRIVATE_KEY or both \
                 SF_CLIENT_SECRET and SF_PASSWORD",
            ));
        };
        let owners = CaseOwners {
            disputes: self.settings.dispute_queue.trim().to_owned(),
            tickets: self.settings.ticket_queue.trim().to_owned(),
        };
        Ok(Some(Cases::new(salesforce.clone(), owners)))
    }

    /// What our operations have to settle with suppliers.
    pub fn escalations(&self) -> Option<Escalations> {
        let Settings {
            incident_queue,
            price_dispute_queue,
            ..
        } = &self.settings;
        let salesforce = self.salesforce.clone()?;
        Some(Escalations::new(salesforce, incident_queue, price_dispute_queue))
    }

    /// Where our staff opens a Case. Empty when Salesforce is not set up.
    pub fn pages(&self) -> &str {
        let Settings { pages, address, .. } = &self.settings;
        let pages = pages.trim();
        if pages.is_empty() { address.trim() } else { pages }
    }
}
