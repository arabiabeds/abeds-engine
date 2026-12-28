//! Partner credentials: the ones in `API_CLIENTS` and the ones developers get in the portal.
//!
//! ```text
//! API_CLIENTS  -> ClientRecord::parse_all -> resolve (organization names) -> configured
//! own_portal.api_credentials -> Clients::reload_issued, again and again   -> issued
//! ```
//!
//! Reading the environment is strict: every mistake stops the start. A skipped record would show up
//! later as a partner's unexplained 401, and a guessed mode or module as a wrong answer that looks
//! like a right one.

use std::collections::HashMap;
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use abeds_foundation::error::{ApiError, Code};
use abeds_foundation::seal::Sealer;
use laravel::rate_limit::{self, Limit};
use serde::Serialize;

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

    fn parse(name: &str) -> Option<Self> {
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
    fn parse(name: &str) -> Option<Self> {
        let name = name.trim().to_ascii_lowercase();
        Self::ALL.into_iter().find(|module| module.as_str() == name)
    }

    fn names() -> String {
        Self::ALL.map(Self::as_str).join(", ")
    }
}

/// A set of modules, where naming none means all of them.
///
/// `API_CLIENTS` leaves the field out for a client without restrictions, so the empty set has to
/// stay the permissive one. An unknown name must therefore be an error: dropping it could empty the
/// set and open everything.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Modules(Vec<Module>);

impl Modules {
    #[must_use]
    pub fn allow(&self, module: Module) -> bool {
        self.0.is_empty() || self.0.contains(&module)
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
        Ok(Self(modules))
    }
}

/// A partner credential. `key` signs in, `name` is for people and defaults to the key.
#[derive(Clone, Debug)]
pub struct Client {
    pub key: String,
    pub secret: Secret,
    pub mode: Mode,
    pub name: String,
    pub modules: Modules,
    pub organization_id: i64,
}

/// The id of an organization the environment names. An unknown name fails: falling back to some
/// organization is a grant nobody made. `owner` starts the message and names the record at fault.
pub(crate) fn find_organization(slugs: &HashMap<String, i64>, slug: &str, owner: &str) -> Result<i64, ConfigError> {
    slugs
        .get(&slug.trim().to_lowercase())
        .copied()
        .ok_or_else(|| ConfigError(format!("{owner} references unknown Organization {slug:?}")))
}

/// One record of `API_CLIENTS`: `key:secret:mode[:name[:modules[:organization]]]`.
///
/// Parsing needs no database, so it runs first and the organization is looked up in
/// [`resolve`](Self::resolve).
#[derive(Clone, Debug)]
pub struct ClientRecord {
    client: Client,
    /// Set when the record names its organization instead of giving the id.
    organization: Option<String>,
}

impl ClientRecord {
    /// Reads the `;`-separated records. Anything unclear stops the start: a guess here would hand
    /// out the wrong secret, mode or module.
    ///
    /// An empty record is skipped, so a `;` at the end does no harm. A key that appears twice is an
    /// error, because the later record would silently replace the secret of the earlier one.
    pub fn parse_all(raw: &str) -> Result<Vec<Self>, ConfigError> {
        let mut records: Vec<Self> = Vec::new();
        for record in raw.split(';').map(str::trim).filter(|record| !record.is_empty()) {
            let record = Self::parse(record)?;
            if records.iter().any(|other| other.client.key == record.client.key) {
                return Err(ConfigError(format!(
                    "API_CLIENTS has a duplicate api key {:?}; each key must appear at most once",
                    record.client.key
                )));
            }
            records.push(record);
        }
        Ok(records)
    }

    // No message repeats the record itself, because it holds the secret.
    //
    // The secret and the name cannot contain a colon. One in the name shifts the fields after it
    // and surfaces as an unknown module, which is why that message mentions the name.
    fn parse(record: &str) -> Result<Self, ConfigError> {
        let fields: Vec<&str> = record.splitn(6, ':').map(str::trim).collect();
        let [key, secret, mode, rest @ ..] = fields.as_slice() else {
            return Err(ConfigError(format!(
                "an API_CLIENTS record has {} ':'-separated field(s); want key:secret:mode[:name[:modules[:org]]]",
                fields.len()
            )));
        };
        if key.is_empty() {
            return Err(ConfigError("an API_CLIENTS record has an empty api key".to_owned()));
        }
        if secret.is_empty() {
            return Err(ConfigError(format!(
                "API_CLIENTS record for key {key:?} has an empty secret"
            )));
        }
        let mode = Mode::parse(&mode.to_ascii_lowercase()).ok_or_else(|| {
            ConfigError(format!(
                "API_CLIENTS record for key {key:?} has mode {mode:?}; want \"live\" or \"test\""
            ))
        })?;

        let field = |index: usize| rest.get(index).copied().filter(|field| !field.is_empty());
        let modules = field(1).map_or(Ok(Vec::new()), |names| {
            names
                .split('|')
                .map(|name| {
                    Module::parse(name).ok_or_else(|| {
                        ConfigError(format!(
                            "API_CLIENTS entry for key {key:?} has an unrecognized module {name:?} (want \
                             '|'-separated values from: {}); if this was meant to be part of the client name, the \
                             name must not contain ':'",
                            Module::names()
                        ))
                    })
                })
                .collect()
        })?;
        // A positive number is an id and is taken as it is; anything else is a name to look up. A
        // record without the field belongs to organization 1.
        let organization = field(2).unwrap_or("1");
        let organization_id = organization.parse().ok().filter(|id: &i64| *id > 0);

        Ok(Self {
            client: Client {
                key: (*key).to_owned(),
                secret: Secret::new(*secret),
                mode,
                name: field(0).unwrap_or(key).to_owned(),
                modules: Modules(modules),
                organization_id: organization_id.unwrap_or_default(),
            },
            organization: organization_id.is_none().then(|| organization.to_owned()),
        })
    }

    /// The credential, once the organization's name is looked up.
    pub fn resolve(self, slugs: &HashMap<String, i64>) -> Result<Client, ConfigError> {
        let mut client = self.client;
        if let Some(slug) = self.organization {
            let owner = format!("API_CLIENTS entry for key {:?}", client.key);
            client.organization_id = find_organization(slugs, &slug, &owner)?;
        }
        Ok(client)
    }
}

/// The refusal of a key that may send again after `wait`, which is told in whole seconds.
fn too_many(wait: Duration) -> ApiError {
    let seconds = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
    let message = format!("too many requests; try again in {seconds} seconds");
    ApiError::new(Code::RateLimited, message).with_detail("retry_after_sec", &seconds)
}

type Index = HashMap<String, Arc<Client>>;

/// Every credential the partner API accepts, for both of its transports. REST and gRPC look a key
/// up here and nowhere else, so an issued key starts and stops on both at once, and the requests of
/// both count together.
#[derive(Debug, Default)]
pub struct Clients {
    configured: Index,
    issued: RwLock<Index>,
    limit: Option<Limit>,
}

impl Clients {
    pub fn new(configured: impl IntoIterator<Item = Client>) -> Self {
        Self {
            configured: index(configured),
            issued: RwLock::default(),
            limit: None,
        }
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

    /// A configured credential wins over an issued one with the same key.
    #[must_use]
    pub fn find(&self, key: &str) -> Option<Arc<Client>> {
        self.configured.get(key).cloned().or_else(|| {
            self.issued
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .get(key)
                .cloned()
        })
    }

    /// Whether nobody could sign in as a partner, which the REST check answers with 503.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.configured.is_empty() && self.issued.read().unwrap_or_else(PoisonError::into_inner).is_empty()
    }

    /// Reads the issued credentials again. On an error the current ones stay, so that a short
    /// database problem locks nobody out.
    ///
    /// It is all or nothing: one credential that cannot be opened keeps the whole new set out. The
    /// Go service issues and disables keys too, so only reading again shows a change.
    pub async fn reload_issued(&self, sealer: &Sealer) -> laravel::Result<()> {
        let mut issued = Vec::new();
        for credential in abeds_db::api_credentials::active().await? {
            let secret = sealer.open_parts(&credential.secret_nonce, &credential.secret_ciphertext)?;
            issued.push(Client {
                key: credential.api_key,
                secret: Secret::new(String::from_utf8(secret)?),
                mode: Mode::parse(&credential.mode)
                    .ok_or_else(|| ConfigError(format!("api credential {} has an unknown mode", credential.id)))?,
                name: credential.name,
                // The table has no modules: an issued key may use everything the deployment has.
                modules: Modules::default(),
                organization_id: credential.organization_id,
            });
        }
        self.replace_issued(issued);
        Ok(())
    }

    /// Replaces the issued credentials as a whole: one that is not in the new set stops working.
    pub fn replace_issued(&self, issued: impl IntoIterator<Item = Client>) {
        *self.issued.write().unwrap_or_else(PoisonError::into_inner) = index(issued);
    }
}

fn index(clients: impl IntoIterator<Item = Client>) -> Index {
    clients
        .into_iter()
        .map(|client| (client.key.clone(), Arc::new(client)))
        .collect()
}
