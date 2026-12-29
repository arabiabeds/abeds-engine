//! The keys that clients sign in to the partner API with, as our own staff looks after them.
//!
//! ```text
//! create          the key and its secret, which is answered here and never again
//! replace_secret  a new secret; the old one ends at once or a day later
//! enable, disable the key goes on under its name, with everything that is booked under it
//! ```
//!
//! A client has one live and one test key at most. What a change takes away ends at once on this server, over REST and
//! gRPC. What it adds comes with the reading after it, and `in_force` in the answer says whether that has happened. The
//! other servers follow with their next reading, seconds later: a leaked secret can work there until then, and longer
//! while they cannot reach the database.
//!
//! A request that is dropped in the middle must not leave a disabled key working, so who calls a change here lets it run
//! [to the end](abeds_db::to_the_end).

use abeds_auth::Secret;
use abeds_auth::client::{Clients, Mode, Module, Modules, Turn, new_pair, new_secret};
use abeds_db::partner_keys::{self, Event, Locked, NewPartnerKey, PartnerKey};
use abeds_db::{Error, Result, client_links, clients};
use abeds_foundation::error::ApiError;
use laravel::db::{self, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{OperatorDesk, input, refused};

const LONGEST_NAME: usize = 200;
const EVENTS_SHOWN: i64 = 200;
/// How long the old secret works when the partner needs time to take the new one.
const GRACE_SECONDS: i64 = 24 * 60 * 60;
/// The key that our documentation prints with its secret. Partners have it in their tests.
const PUBLIC_SANDBOX: &str = "abeds_test_pk_7f3c1d29";

/// A key as the pages of our staff read it.
#[derive(Debug, Serialize)]
pub struct KeyView {
    #[serde(flatten)]
    key: PartnerKey,
    /// Whether everybody knows it. It can be neither disabled nor get another secret.
    public_sandbox: bool,
    /// Whether this server treats it as it is stored, see [`Clients::is_in_force`].
    in_force: bool,
}

impl KeyView {
    fn new(key: PartnerKey, clients: &Clients) -> Self {
        Self {
            public_sandbox: key.api_key == PUBLIC_SANDBOX,
            in_force: clients.is_in_force(&key),
            key,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct NewKeyForm {
    pub client_id: i64,
    pub mode: String,
    /// The name of the client when it is empty.
    pub name: String,
    /// Empty for everything.
    pub modules: Vec<String>,
}

/// Everything that can be changed. What is missing is taken away.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct KeyForm {
    pub name: String,
    pub modules: Vec<String>,
    /// Only a test key names its client here. That of a live key is chosen on the client.
    pub client_id: Option<i64>,
}

impl OperatorDesk<'_> {
    pub async fn partner_keys(&self) -> Result<Vec<KeyView>> {
        let keys = partner_keys::of_organization(self.operator.organization_id).await?;
        let clients = &self.retail.clients;
        Ok(keys.into_iter().map(|key| KeyView::new(key, clients)).collect())
    }

    /// What was done to a key, the newest first.
    pub async fn partner_key_events(&self, api_key: &str) -> Result<Vec<Event>> {
        let events = partner_keys::events(self.operator.organization_id, api_key, EVENTS_SHOWN).await?;
        events.ok_or_else(no_such_key)
    }

    /// Makes a key for a client. Nobody can read its secret later.
    pub async fn create_partner_key(&self, form: &NewKeyForm) -> Result<(KeyView, Secret)> {
        let client_id = form.client_id;
        if client_id <= 0 {
            let message = "client_id is required: a key belongs to a client";
            return Err(input::invalid("client_id", message));
        }
        let mode = Mode::parse(&form.mode).ok_or_else(|| input::invalid("mode", "mode must be live or test"))?;
        let (name, modules) = fields(&form.name, &form.modules)?;
        let modules = modules.to_names();
        let (api_key, secret) = new_pair(mode);
        let has_one = || {
            let mode = mode.as_str();
            let message =
                format!("this client already has a {mode} key; rotate its secret, or enable it if it is disabled");
            refused(ApiError::conflict(message))
        };

        let organization_id = self.operator.organization_id;
        let actor = &self.operator.name;
        let turn = self.retail.clients.turn().await;
        let made = db::transaction(async |tx| {
            let sealed = self.retail.clients.seal(tx, &secret).await?;
            client_links::lock(tx, organization_id, client_id).await?;
            let client = clients::find(organization_id, client_id)
                .await?
                .ok_or_else(no_such_key)?;
            if mode == Mode::Live && !partner_keys::give_to_client(tx, client_id, &api_key, actor).await? {
                return Err(has_one());
            }
            let new = NewPartnerKey {
                organization_id,
                name: if name.is_empty() { &client.name } else { name },
                api_key: &api_key,
                mode: mode.as_str(),
                modules: modules.as_deref(),
                client_id: (mode == Mode::Test).then_some(client_id),
                secret: sealed,
            };
            let id = partner_keys::create(tx, new, actor).await?;
            let id = id.ok_or_else(|| Error::msg("a new partner key has a name that is taken"))?;
            let details = json!({ "mode": mode, "client_id": client_id, "modules": modules });
            self.written(tx, id, "created", details).await
        });
        let key = turn
            .write(made)
            .await
            .map_err(|error| match db::is_unique_violation(&error) {
                true => has_one(),
                false => error,
            })?;
        Ok((self.put_into_force(turn, key).await, secret))
    }

    /// Gives a key another secret. `old_ends` is `now`, or `after_24_hours` for a partner that has to take the new one
    /// first.
    ///
    /// While an older secret still has its time, another one cannot get some: it would end the first one early.
    pub async fn replace_partner_secret(&self, api_key: &str, old_ends: &str) -> Result<(KeyView, Secret)> {
        let grace = match old_ends {
            "now" => 0,
            "after_24_hours" => GRACE_SECONDS,
            _ => {
                let message = "old_secret_ends must be now or after_24_hours";
                return Err(input::invalid("old_secret_ends", message));
            }
        };
        keep_public(api_key)?;
        let turn = self.retail.clients.turn().await;
        let replaced = db::transaction(async |tx| {
            let key = self.lock_key(tx, api_key).await?;
            if !key.is_active {
                let message = "the key is disabled; enable it before rotating its secret";
                return Err(refused(ApiError::conflict(message)));
            }
            if grace > 0 && key.is_rotating {
                let message = "the last rotation's old secret is still valid; wait until it ends, or rotate with \
                               old_secret_ends now";
                return Err(refused(ApiError::conflict(message)));
            }
            let mode = Mode::parse(&key.mode).ok_or_else(|| Error::msg("a partner key has an unknown mode"))?;
            let secret = new_secret(mode);
            let sealed = self.retail.clients.seal(tx, &secret).await?;
            let until = partner_keys::replace_secret(tx, key.id, sealed, grace, &self.operator.name).await?;
            let details = json!({ "previous_secret_until": until });
            Ok((self.written(tx, key.id, "rotated", details).await?, secret))
        });
        let (key, secret) = turn.write(replaced).await?;
        Ok((self.put_into_force(turn, key).await, secret))
    }

    /// Disables or enables a key. One that is so already stays as it is.
    pub async fn set_partner_key_active(&self, api_key: &str, is_active: bool) -> Result<KeyView> {
        if !is_active {
            keep_public(api_key)?;
        }
        let turn = self.retail.clients.turn().await;
        let changed = db::transaction(async |tx| {
            let key = self.lock_key(tx, api_key).await?;
            if key.is_active == is_active {
                return find(tx, key.id).await;
            }
            if is_active {
                // It is disabled, so a server that still takes it is behind. It comes back like a new key.
                turn.remove(api_key);
            }
            partner_keys::set_active(tx, key.id, is_active, &self.operator.name).await?;
            let action = if is_active { "enabled" } else { "disabled" };
            self.written(tx, key.id, action, json!({})).await
        });
        let key = turn.write(changed).await?;
        Ok(self.put_into_force(turn, key).await)
    }

    pub async fn update_partner_key(&self, api_key: &str, form: &KeyForm) -> Result<KeyView> {
        let (name, modules) = fields(&form.name, &form.modules)?;
        if name.is_empty() {
            return Err(input::invalid("name", "name is required"));
        }
        let modules = modules.to_names();
        let client_id = form.client_id;
        let turn = self.retail.clients.turn().await;
        let changed = db::transaction(async |tx| {
            // The client before the key, as when one is made.
            if let Some(client_id) = client_id {
                let client = client_links::lock(tx, self.operator.organization_id, client_id).await?;
                client.ok_or_else(no_such_key)?;
            }
            let key = self.lock_key(tx, api_key).await?;
            if client_id.is_some() && key.mode == Mode::Live.as_str() {
                let message = "a live key's client is set on the client account";
                return Err(input::invalid("client_id", message));
            }
            partner_keys::update(tx, key.id, name, modules.as_deref(), client_id, &self.operator.name).await?;
            let details = json!({ "name": name, "modules": modules, "client_id": client_id });
            self.written(tx, key.id, "updated", details).await
        });
        let key = turn
            .write(changed)
            .await
            .map_err(|error| match db::is_unique_violation(&error) {
                true => refused(ApiError::conflict("that client already has a test key").with_field("client_id")),
                false => error,
            })?;
        Ok(self.put_into_force(turn, key).await)
    }

    async fn lock_key(&self, tx: &mut Transaction<'_>, api_key: &str) -> Result<Locked> {
        let key = partner_keys::lock(tx, self.operator.organization_id, api_key).await?;
        key.ok_or_else(no_such_key)
    }

    /// Notes a change that was made, and answers with the key as it is now.
    async fn written(&self, tx: &mut Transaction<'_>, id: i64, action: &str, details: Value) -> Result<PartnerKey> {
        partner_keys::record(tx, id, action, &self.operator.name, details).await?;
        find(tx, id).await
    }

    /// Lets a saved change count here, and answers with the key as the pages read it.
    async fn put_into_force(&self, mut turn: Turn<'_>, key: PartnerKey) -> KeyView {
        turn.apply(&key);
        turn.confirm().await;
        KeyView::new(key, &self.retail.clients)
    }
}

async fn find(tx: &mut Transaction<'_>, id: i64) -> Result<PartnerKey> {
    partner_keys::find(tx, id).await?.ok_or_else(no_such_key)
}

/// The name and the modules, as a new key and a changed one have them.
fn fields<'a>(name: &'a str, modules: &[String]) -> Result<(&'a str, Modules)> {
    let name = name.trim();
    if name.chars().count() > LONGEST_NAME {
        return Err(input::invalid("name", "name must be at most 200 characters"));
    }
    let modules = Modules::chosen(modules.iter().map(String::as_str)).map_err(|unknown| {
        let message = format!("unknown module {unknown:?}; want any of: {}", Module::names());
        input::invalid("modules", message)
    })?;
    Ok((name, modules))
}

fn keep_public(api_key: &str) -> Result<()> {
    if api_key != PUBLIC_SANDBOX {
        return Ok(());
    }
    let message = "the public sandbox key is printed in the documentation and in partners' tests; it cannot be rotated or \
                   disabled";
    Err(refused(ApiError::conflict(message)))
}

fn no_such_key() -> Error {
    refused(ApiError::not_found("no such partner key or client"))
}
