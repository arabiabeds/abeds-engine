//! The partner keys that work, as this process holds them.
//!
//! ```text
//! own_portal.api_credentials -> Clients::reload, again and again -> one table for REST and gRPC
//! ```
//!
//! A request costs no database read. The keys themselves are looked after in [`partner_keys`](crate::partner_keys) and
//! [`developer_keys`](crate::developer_keys).

use std::collections::HashMap;
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use abeds_db::api_credentials::{self, ApiCredential};
use abeds_db::partner_keys::{self, Sealed};
use abeds_foundation::error::{ApiError, Code};
use abeds_foundation::seal::Sealer;
use jiff::Timestamp;
use laravel::db::Transaction;
use laravel::rate_limit::{self, Limit};
use serde::Serialize;
use tokio::sync::Mutex;

use crate::access_token::{self, Signer};
use crate::{ConfigError, Principal, Secret};

/// What a partner's writes do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Live,
    /// Validates writes and stores none of them. Because it answers like a success, it must never
    /// be the fallback for a mode that cannot be read.
    Test,
}

impl Mode {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::Test => "test",
        }
    }

    /// Takes the word as it is stored and sent, and no other spelling.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        [Self::Live, Self::Test].into_iter().find(|mode| mode.as_str() == name)
    }
}

/// What a customer can buy, and a deployment can switch off.
///
/// The configuration spells the names out, so they are fixed. `SupplierMapping` is a product of its
/// own and not a part of `Content`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Module {
    Content,
    Geography,
    Search,
    Booking,
    Messaging,
    Webhooks,
    SupplierMapping,
}

impl Module {
    pub const ALL: [Self; 7] = [
        Self::Content,
        Self::Geography,
        Self::Search,
        Self::Booking,
        Self::Messaging,
        Self::Webhooks,
        Self::SupplierMapping,
    ];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Content => "content",
            Self::Geography => "geography",
            Self::Search => "search",
            Self::Booking => "booking",
            Self::Messaging => "messaging",
            Self::Webhooks => "webhooks",
            Self::SupplierMapping => "supplier_mapping",
        }
    }

    /// Ignores case and surrounding spaces.
    pub(crate) fn parse(name: &str) -> Option<Self> {
        let name = name.trim().to_ascii_lowercase();
        Self::ALL.into_iter().find(|module| module.as_str() == name)
    }

    /// All of them, as a message lists them.
    #[must_use]
    pub fn names() -> String {
        Self::ALL.map(Self::as_str).join(", ")
    }
}

/// A set of modules, where naming none means all of them.
///
/// The setting and the table leave them out for whoever has no restrictions. A list whose every name is unknown is not
/// that: it allows nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Modules(Option<Vec<Module>>);

impl Modules {
    #[must_use]
    pub fn allow(&self, module: Module) -> bool {
        self.0.as_ref().is_none_or(|modules| modules.contains(&module))
    }

    /// The modules of a key as they are stored. A name we do not know grants nothing here: only the other service has that
    /// module.
    fn stored(names: Option<&[String]>) -> Self {
        Self(names.map(|names| names.iter().filter_map(|name| Module::parse(name)).collect()))
    }

    /// Those of a key as somebody writes them down, where none of them means all. The error is the name that is unknown.
    pub fn chosen<'a>(names: impl IntoIterator<Item = &'a str>) -> Result<Self, &'a str> {
        let mut modules = Vec::new();
        for name in names {
            let module = Module::parse(name).ok_or(name)?;
            if !modules.contains(&module) {
                modules.push(module);
            }
        }
        Ok(Self(Some(modules).filter(|modules| !modules.is_empty())))
    }

    /// Their names as they are stored: `None` for all of them.
    #[must_use]
    pub fn to_names(&self) -> Option<Vec<String>> {
        let names = |modules: &Vec<Module>| modules.iter().map(|module| module.as_str().to_owned()).collect();
        self.0.as_ref().map(names)
    }

    /// Reads `ENABLED_MODULES`. Only a value of length zero means "all"; one that names no module,
    /// such as `" "` or `","`, is a mistake.
    ///
    /// A typo has to stop the start. Otherwise the deployment looks healthy and answers 404 on a
    /// product somebody paid for.
    pub fn parse(raw: &str) -> Result<Self, ConfigError> {
        if raw.is_empty() {
            return Ok(Self::default());
        }

        let mut modules = Vec::new();
        for name in raw.split(',').filter(|name| !name.trim().is_empty()) {
            let module = Module::parse(name).ok_or_else(|| {
                ConfigError(format!(
                    "ENABLED_MODULES contains an unrecognized module {name:?} in {raw:?} (want a comma-separated \
                     subset of: {}); leave the variable unset to mount every module",
                    Module::names()
                ))
            })?;
            if !modules.contains(&module) {
                modules.push(module);
            }
        }
        if modules.is_empty() {
            return Err(ConfigError(format!(
                "ENABLED_MODULES is set to {raw:?} but names no module; leave it unset to mount every module ({})",
                Module::names()
            )));
        }
        Ok(Self(Some(modules)))
    }
}

/// A partner credential. `key` signs in, `name` is for people.
#[derive(Clone, Debug)]
pub struct Client {
    pub key: String,
    pub secret: Secret,
    /// The secret before the last change, and until when it still works. The partner has that long to take the new one.
    pub previous: Option<(Secret, Timestamp)>,
    pub mode: Mode,
    pub name: String,
    pub modules: Modules,
    pub organization_id: i64,
    /// Whether it is the test key of a developer's account, and no partner's.
    pub is_developer: bool,
}

impl Client {
    /// A partner's key of the first organization that may call everything.
    pub fn new(key: impl Into<String>, secret: impl Into<String>, mode: Mode) -> Self {
        let key = key.into();
        Self {
            name: key.clone(),
            key,
            secret: Secret::new(secret),
            previous: None,
            mode,
            modules: Modules::default(),
            organization_id: 1,
            is_developer: false,
        }
    }

    /// The secrets that work now, each with the moment it stops when that is known. The current one comes first.
    pub fn secrets(&self, now: Timestamp) -> impl Iterator<Item = (&Secret, Option<Timestamp>)> {
        let previous = self.previous.as_ref();
        let previous = previous.filter(|(_, until)| now.as_second() < until.as_second());
        let previous = previous.map(|(secret, until)| (secret, Some(*until)));
        [(&self.secret, None)].into_iter().chain(previous)
    }

    /// Opens a stored key. `None` when its secret cannot be read. The flag is `false` when the one before it cannot be.
    fn open(sealer: &Sealer, stored: &ApiCredential) -> Option<(Self, bool)> {
        let open = |nonce: &[u8], ciphertext: &[u8]| unseal(sealer, nonce, ciphertext);
        let secret = open(&stored.secret_nonce, &stored.secret_ciphertext)?;
        let mut previous = None;
        if let (Some(nonce), Some(ciphertext), Some(until)) = (
            &stored.previous_secret_nonce,
            &stored.previous_secret_ciphertext,
            stored.previous_secret_until,
        ) {
            previous = Some((open(nonce, ciphertext), until));
        }
        let is_whole = !matches!(previous, Some((None, _)));
        let client = Self {
            key: stored.api_key.clone(),
            secret,
            previous: previous.and_then(|(secret, until)| Some((secret?, until))),
            mode: Mode::parse(&stored.mode)?,
            name: stored.name.clone(),
            modules: Modules::stored(stored.modules.as_deref()),
            organization_id: stored.organization_id,
            is_developer: stored.is_developer,
        };
        Some((client, is_whole))
    }
}

/// The id of an organization the environment names. An unknown name fails: falling back to some
/// organization is a grant nobody made. `owner` starts the message and names the record at fault.
pub(crate) fn find_organization(slugs: &HashMap<String, i64>, slug: &str, owner: &str) -> Result<i64, ConfigError> {
    slugs
        .get(&slug.trim().to_lowercase())
        .copied()
        .ok_or_else(|| ConfigError(format!("{owner} references unknown Organization {slug:?}")))
}

/// `None` for an empty secret too, because anybody could sign with it.
fn unseal(sealer: &Sealer, nonce: &[u8], ciphertext: &[u8]) -> Option<Secret> {
    let secret = String::from_utf8(sealer.open_parts(nonce, ciphertext).ok()?).ok()?;
    (!secret.is_empty()).then(|| Secret::new(secret))
}

/// A new key and its secret. The first letters tell the two apart, and a test key from a live one.
#[must_use]
pub fn new_pair(mode: Mode) -> (String, Secret) {
    let key = format!("abeds_{}_pk_{}", mode.as_str(), hex::encode(rand::random::<[u8; 8]>()));
    (key, new_secret(mode))
}

#[must_use]
pub fn new_secret(mode: Mode) -> Secret {
    let secret = hex::encode(rand::random::<[u8; 20]>());
    Secret::new(format!("abeds_{}_sk_{secret}", mode.as_str()))
}

/// The refusal of a key that may send again after `wait`, which is told in whole seconds.
fn too_many(wait: Duration) -> ApiError {
    let seconds = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
    let message = format!("too many requests; try again in {seconds} seconds");
    ApiError::new(Code::RateLimited, message).with_detail("retry_after_sec", &seconds)
}

type Index = HashMap<String, Arc<Client>>;

/// Every credential the partner API accepts, for both of its transports. REST and gRPC look a key
/// up here and nowhere else, so a key starts and stops on both at once, and the requests of
/// both count together.
#[derive(Default)]
pub struct Clients {
    index: RwLock<Index>,
    /// Opens and seals the secrets in the database. `None` for a table that was filled by hand.
    sealer: Option<Sealer>,
    limit: Option<Limit>,
    /// `None` when this server takes no access tokens.
    tokens: Option<Signer>,
    /// What the last reload found. Held while the keys are read, so that an older read never replaces a newer one.
    found: Mutex<Option<Found>>,
}

/// What there is to say about the keys of a reload.
#[derive(PartialEq, Eq)]
struct Found {
    has_partner: bool,
    /// The keys with a secret that cannot be opened.
    unreadable: Vec<String>,
}

impl Clients {
    /// The keys in the database. There are none before the first [`reload`](Self::reload).
    #[must_use]
    pub fn stored(sealer: Sealer) -> Self {
        Self {
            sealer: Some(sealer),
            ..Self::default()
        }
    }

    /// Exactly these keys, whatever is in the database.
    pub fn new(clients: impl IntoIterator<Item = Client>) -> Self {
        let table = Self::default();
        table.replace(clients);
        table
    }

    /// Lets no key send more requests than this, so that one partner cannot take the server away from
    /// all others.
    #[must_use]
    pub fn limited_to(self, limit: Limit) -> Self {
        Self {
            limit: Some(limit),
            ..self
        }
    }

    /// Takes access tokens too, beside signed requests.
    #[must_use]
    pub fn with_tokens(self, signer: Signer) -> Self {
        Self {
            tokens: Some(signer),
            ..self
        }
    }

    #[must_use]
    pub fn signer(&self) -> Option<&Signer> {
        self.tokens.as_ref()
    }

    /// The access token in an `Authorization` value, with what checks it. A server that takes none finds none, and answers
    /// such a value like any other it does not know.
    pub(crate) fn token<'a>(&self, header: &'a str) -> Option<(&Signer, &'a str)> {
        self.tokens.as_ref().zip(access_token::from_header(header))
    }

    /// Whether a value presents an access token that this server would take.
    #[must_use]
    pub fn takes_token(&self, header: &str) -> bool {
        self.token(header).is_some()
    }

    /// Counts a request to `module`, or refuses it when its key has sent too many.
    ///
    /// A key may use up its limit at once and then gets one request back at a time. What belongs to a
    /// booking is neither counted nor refused, from the quote to the cancellation: a guest is waiting
    /// for it, and a late cancellation costs money.
    pub async fn admit(&self, caller: &Principal, module: Option<Module>) -> Result<(), ApiError> {
        let Some(limit) = self.limit else { return Ok(()) };
        if !matches!(caller, Principal::Partner(_)) || module == Some(Module::Booking) {
            return Ok(());
        }
        match rate_limit::attempt(&caller.log_name(), limit).await {
            Ok(counted) => counted.map(drop).map_err(|refused| too_many(*refused.retry_after())),
            // The limit protects the partners from each other. It must not be what keeps them out.
            Err(error) => {
                tracing::error!(%error, "a partner's request could not be counted");
                Ok(())
            }
        }
    }

    #[must_use]
    pub fn find(&self, key: &str) -> Option<Arc<Client>> {
        self.read(|index| index.get(key).cloned())
    }

    /// Whether any partner could sign in. The key of a developer is none: it is made here, and works also where the keys of
    /// the partners are still missing.
    #[must_use]
    pub fn has_partner(&self) -> bool {
        self.read(|index| index.values().any(|client| !client.is_developer))
    }

    /// Reads the keys again. On an error the current ones stay, so that a short database problem locks nobody out.
    ///
    /// A key that cannot be opened is left out alone: one damaged row costs one partner and not all of them. When none can
    /// be, it is the key of this server that is wrong. The Go service changes keys too, so only reading again shows a
    /// change.
    pub async fn reload(&self) -> laravel::Result<()> {
        let Some(sealer) = &self.sealer else { return Ok(()) };
        let mut last = self.found.lock().await;
        let mut clients = Vec::new();
        let mut unreadable = Vec::new();
        for stored in api_credentials::active().await? {
            let opened = Client::open(sealer, &stored);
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

        let found = Found {
            has_partner: clients.iter().any(|client| !client.is_developer),
            unreadable,
        };
        if last.as_ref() != Some(&found) {
            found.report(clients.len());
        }
        *last = Some(found);
        self.replace(clients);
        Ok(())
    }

    /// Replaces the keys as a whole: one that is not in the new set stops working.
    pub fn replace(&self, clients: impl IntoIterator<Item = Client>) {
        let index = clients
            .into_iter()
            .map(|client| (client.key.clone(), Arc::new(client)))
            .collect();
        *self.index.write().unwrap_or_else(PoisonError::into_inner) = index;
    }

    /// Seals a secret for the table.
    ///
    /// Our key has to open one of the newest secrets there. One sealed with another key would look saved, and no server
    /// could read it.
    pub async fn seal(&self, tx: &mut Transaction<'_>, secret: &Secret) -> laravel::Result<Sealed> {
        let sealer = self.sealer.as_ref();
        let sealer = sealer.ok_or_else(|| ConfigError("these partner keys are not kept in the database".to_owned()))?;
        let newest = partner_keys::newest_secrets(tx).await?;
        let opens = |stored: &Sealed| {
            let secret = sealer.open_parts(&stored.secret_nonce, &stored.secret_ciphertext);
            secret.is_ok_and(|secret| !secret.is_empty())
        };
        if !newest.is_empty() && !newest.iter().any(opens) {
            let message = "SUPPLIER_CREDENTIALS_KEY does not open the secrets already stored; restore the key they were \
                           saved with";
            tracing::error!(message);
            return Err(laravel::Error::new(500, ApiError::new(Code::Internal, message)));
        }
        let (secret_nonce, secret_ciphertext) = sealer.seal_parts(secret.expose().as_bytes());
        Ok(Sealed {
            secret_nonce,
            secret_ciphertext,
        })
    }

    /// The secret of a row that this server can read.
    pub(crate) fn unseal(&self, nonce: &[u8], ciphertext: &[u8]) -> Option<Secret> {
        unseal(self.sealer.as_ref()?, nonce, ciphertext)
    }

    fn read<T>(&self, look: impl FnOnce(&Index) -> T) -> T {
        look(&self.index.read().unwrap_or_else(PoisonError::into_inner))
    }
}

impl Found {
    fn report(&self, keys: usize) {
        if !self.unreadable.is_empty() {
            let keys = &self.unreadable;
            tracing::error!(
                ?keys,
                "these partner keys have a secret that cannot be opened: change it at /admin/clients"
            );
        }
        if self.has_partner {
            tracing::info!(keys, "the partner keys are loaded");
        } else {
            tracing::error!(
                "there is no partner key, so the partner API is not available: run partner-keys:import, or create keys at \
                 /admin/clients"
            );
        }
    }
}
