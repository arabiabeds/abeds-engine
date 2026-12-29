//! The turn to change which partner keys work here.
//!
//! ```text
//! a reading   the turn -> every key that works -> the table
//! a write     the turn -> the row is saved -> the table has the key as that row says -> a reading
//! ```
//!
//! There is one at a time, from the first statement to the table. A reading that began before a write and ended after it
//! would bring a disabled key back.
//!
//! What a write takes away (the key, an older secret, a module) ends by the row it saved, so it ends also when the reading
//! after it fails. What it adds comes in by a reading only, because the supplier rules of its client have to be read after
//! the key: older ones do not know the key, and a key without a rule is sold every supplier.

use std::time::Duration;

use abeds_db::api_credentials;
use abeds_db::partner_keys::PartnerKey;
use tokio::sync::MutexGuard;
use tokio::time::timeout;

use super::{Client, Clients};
use crate::ConfigError;

/// How long a reading or a write may take, because everybody else waits for it.
const PATIENCE: Duration = Duration::from_secs(15);

/// Which suppliers each client may be sold, as far as the keys have to know: see [`Clients::under`].
#[async_trait::async_trait]
pub trait SupplierRules: Send + Sync {
    /// Reads them again. On an error the current ones stay.
    async fn reload(&self) -> laravel::Result<()>;

    /// Whether they were ever read. Nobody can search or book before that.
    fn are_loaded(&self) -> bool;
}

/// Nobody else reads or writes the keys as long as it is held.
pub struct Turn<'a> {
    clients: &'a Clients,
    last: MutexGuard<'a, Option<Found>>,
}

/// What there is to say about the keys of a reading.
#[derive(PartialEq, Eq)]
pub(super) struct Found {
    has_partner: bool,
    /// The keys with a secret that cannot be opened.
    unreadable: Vec<String>,
    /// The new keys that are refused until the supplier rules can be read.
    waiting: Vec<String>,
}

impl Clients {
    /// Waits for the turn. Who holds it must not ask for another one.
    pub async fn turn(&self) -> Turn<'_> {
        Turn {
            clients: self,
            last: self.found.lock().await,
        }
    }
}

impl Turn<'_> {
    /// Saves something, unless it takes too long.
    pub async fn write<T>(&self, work: impl Future<Output = laravel::Result<T>>) -> laravel::Result<T> {
        timeout(PATIENCE, work).await?
    }

    /// Lets a saved change of a key count. Call it right after the write, with nothing to wait for in between.
    ///
    /// The key is taken from the row as a whole and nothing of what the table had is kept: another server may have changed
    /// it since, and a secret that was ended there must not come back here. A key that the table does not have is not
    /// added: [`confirm`](Self::confirm) does that.
    pub fn apply(&self, key: &PartnerKey) {
        let stored = key.credential().and_then(|stored| self.clients.open(&stored));
        self.clients.change(|index| {
            if index.remove(&key.api_key).is_some()
                && let Some((client, _)) = stored
            {
                index.insert(client.key.clone(), client.into());
            }
        });
    }

    /// Refuses a key from now on.
    pub fn remove(&self, api_key: &str) {
        self.clients.change(|index| drop(index.remove(api_key)));
    }

    /// Refuses the keys of a developer whose account is disabled or gone.
    pub fn remove_developer(&self, portal_user_id: i64) {
        self.clients
            .change(|index| index.retain(|_, client| client.portal_user_id != Some(portal_user_id)));
    }

    /// The reading after a write. The write is saved, so a failure is only logged: the next reading makes up for it.
    pub async fn confirm(&mut self) {
        if let Err(error) = self.reload().await {
            tracing::error!(%error, "the partner keys could not be read again after a change");
        }
    }

    /// See [`Clients::reload`].
    pub async fn reload(&mut self) -> laravel::Result<()> {
        timeout(PATIENCE, self.read()).await?
    }

    async fn read(&mut self) -> laravel::Result<()> {
        if self.clients.sealer.is_none() {
            return Ok(());
        }
        let mut clients = Vec::new();
        let mut unreadable = Vec::new();
        for stored in api_credentials::active().await? {
            let opened = self.clients.open(&stored);
            if !matches!(opened, Some((_, true))) {
                unreadable.push(stored.api_key);
            }
            clients.extend(opened.map(|(client, _)| client));
        }
        if clients.is_empty() && !unreadable.is_empty() {
            return Err(
                ConfigError("SUPPLIER_CREDENTIALS_KEY opens none of the stored partner keys".to_owned()).into(),
            );
        }

        let (waiting, reason) = self.hold_back(&mut clients).await;
        let found = Found {
            has_partner: clients.iter().any(|client| client.portal_user_id.is_none()),
            unreadable,
            waiting,
        };
        if self.last.as_ref() != Some(&found) {
            found.report(clients.len(), reason);
        }
        *self.last = Some(found);
        self.clients.replace(clients);
        Ok(())
    }

    /// Takes out the keys that are new here when the supplier rules cannot be read now, and answers with their names and
    /// the reason.
    async fn hold_back(&self, clients: &mut Vec<Client>) -> (Vec<String>, Option<laravel::Error>) {
        let is_new = |client: &Client| self.clients.find(&client.key).is_none();
        let (Some(rules), true) = (&self.clients.rules, clients.iter().any(is_new)) else {
            return Default::default();
        };
        match rules.reload().await {
            // Rules that were never read refuse every search and booking themselves. The partner can read and cancel.
            Err(error) if rules.are_loaded() => {
                let waiting = clients.extract_if(.., |client| is_new(client));
                (waiting.map(|client| client.key).collect(), Some(error))
            }
            _ => Default::default(),
        }
    }
}

impl Found {
    fn report(&self, keys: usize, reason: Option<laravel::Error>) {
        if !self.unreadable.is_empty() {
            let keys = &self.unreadable;
            tracing::error!(
                ?keys,
                "these partner keys have a secret that cannot be opened: change it at /admin/clients"
            );
        }
        if let Some(error) = reason {
            let keys = &self.waiting;
            tracing::error!(
                ?keys,
                %error,
                "these new partner keys are refused until the supplier rules can be read"
            );
        }
        if self.has_partner {
            tracing::info!(keys, "the partner keys are loaded");
        } else if self.waiting.is_empty() {
            tracing::error!(
                "there is no partner key, so the partner API is not available: run partner-keys:import, or create keys at \
                 /admin/clients"
            );
        }
    }
}
