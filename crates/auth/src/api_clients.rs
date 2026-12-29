//! `API_CLIENTS`, where the keys of the partners were before they moved into the database.
//!
//! Nobody signs in from the variable any more. [`import`] copies its records into `own_portal.api_credentials`, once and by
//! hand, and [`report_left_over`] says at the start which of them the table does not have.
//!
//! Reading it is strict: a guessed secret, mode or module would be stored for good. No message repeats a record, because it
//! holds the secret, and messages end up in logs. They name the record by its key or its place.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use abeds_db::organizations;
use abeds_db::partner_keys::{self, NewPartnerKey, Stored};
use laravel::Result;
use laravel::db::{self, Transaction};
use serde_json::json;

use crate::client::{Client, Clients, Mode, Module, Modules, find_organization};
use crate::{ConfigError, Secret};

/// Who the import is in the history of a key.
const ACTOR: &str = "import-partner-keys";
/// The width of the column.
const LONGEST_KEY: usize = 128;

/// One record: `key:secret:mode[:name[:modules[:organization]]]`.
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
    /// Reads the `;`-separated records. Anything unclear is an error.
    ///
    /// An empty record is skipped, so a `;` at the end does no harm. A key that appears twice is an
    /// error, because the later record would silently replace the secret of the earlier one.
    pub fn parse_all(raw: &str) -> Result<Vec<Self>, ConfigError> {
        let mut records: Vec<Self> = Vec::new();
        for (at, record) in raw.split(';').map(str::trim).enumerate() {
            if record.is_empty() {
                continue;
            }
            let record = Self::parse(record, at + 1)?;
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

    // The secret and the name cannot contain a colon. One in either shifts the fields after it and surfaces as an unknown
    // mode or module, which is why those messages mention it and do not repeat the word: it can be a part of the secret.
    fn parse(record: &str, place: usize) -> Result<Self, ConfigError> {
        let fields: Vec<&str> = record.splitn(6, ':').map(str::trim).collect();
        let [key, secret, mode, rest @ ..] = fields.as_slice() else {
            return Err(ConfigError(format!(
                "API_CLIENTS record {place} has {} ':'-separated field(s); want \
                 key:secret:mode[:name[:modules[:org]]]",
                fields.len()
            )));
        };
        if key.is_empty() {
            return Err(ConfigError(format!("API_CLIENTS record {place} has an empty api key")));
        }
        if secret.is_empty() {
            return Err(ConfigError(format!(
                "API_CLIENTS record for key {key:?} has an empty secret"
            )));
        }
        let mode = Mode::parse(&mode.to_ascii_lowercase()).ok_or_else(|| {
            ConfigError(format!(
                "API_CLIENTS record for key {key:?} has a mode that is neither \"live\" nor \"test\" (a secret must not \
                 contain ':')"
            ))
        })?;

        let field = |index: usize| rest.get(index).copied().filter(|field| !field.is_empty());
        let modules = field(1).map_or(Ok(Modules::default()), |names| Modules::chosen(names.split('|')));
        let modules = modules.map_err(|_| {
            ConfigError(format!(
                "API_CLIENTS entry for key {key:?} has an unrecognized module (want '|'-separated values from: {}); if \
                 this was meant to be part of the client name, the name must not contain ':'",
                Module::names()
            ))
        })?;
        // A positive number is an id and is taken as it is; anything else is a name to look up. A
        // record without the field belongs to organization 1.
        let organization = field(2).unwrap_or("1");
        let organization_id = organization.parse().ok().filter(|id: &i64| *id > 0);

        Ok(Self {
            client: Client {
                name: field(0).unwrap_or(key).to_owned(),
                modules,
                organization_id: organization_id.unwrap_or_default(),
                ..Client::new(*key, *secret, mode)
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

/// What an import did, by key.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Import {
    /// They were not in the table.
    pub added: Vec<String>,
    /// They are there just as in the variable.
    pub unchanged: Vec<String>,
    /// An operator has changed them since they were stored. What the table says stands, and nothing is compared.
    pub kept: Vec<String>,
    /// Live keys that no client has. Their live bookings are refused, before the import as after it.
    pub without_client: Vec<String>,
}

/// Stores the keys of `raw` that the table does not have, reads all of them back and compares them. Any difference takes
/// everything back: which of the two is right is not ours to say.
///
/// It can be repeated. A dry run does the same and takes it back too.
pub async fn import(clients: &Clients, raw: &str, is_dry: bool) -> Result<Import> {
    let wanted = to_import(raw).await?;
    let mut tx = db::begin().await?;
    let import = import_into(&mut tx, clients, &wanted).await?;
    if is_dry {
        tx.rollback().await?;
    } else {
        tx.commit().await?;
    }
    Ok(import)
}

/// The keys of the variable, unless there is something in it that must not be stored.
async fn to_import(raw: &str) -> Result<Vec<Client>> {
    // They would become a part of the first key. It is how some tools hand on the line of an env file.
    if raw.trim_start().starts_with(['"', '\'']) {
        let message = "API_CLIENTS starts with a quote character: the quotes of the env file reached the value";
        return Err(ConfigError(message.to_owned()).into());
    }
    let records = ClientRecord::parse_all(raw)?;
    if records.is_empty() {
        let message = "API_CLIENTS is not set for this command; there is nothing to import";
        return Err(ConfigError(message.to_owned()).into());
    }
    let organizations = organizations::ids_by_slug().await?;
    let mut clients = Vec::new();
    for record in records {
        let client = record.resolve(&organizations)?;
        if client.key.len() > LONGEST_KEY {
            let message = "API_CLIENTS has an api key longer than 128 characters; the table cannot hold it";
            return Err(ConfigError(message.to_owned()).into());
        }
        if !organizations.values().any(|id| *id == client.organization_id) {
            let (key, id) = (&client.key, client.organization_id);
            let message = format!("key {key:?} names organization {id}, which does not exist");
            return Err(ConfigError(message).into());
        }
        clients.push(client);
    }
    Ok(clients)
}

async fn import_into(tx: &mut Transaction<'_>, clients: &Clients, wanted: &[Client]) -> Result<Import> {
    let keys: Vec<String> = wanted.iter().map(|client| client.key.clone()).collect();
    let there = partner_keys::stored(tx, &keys).await?;
    let mut import = Import::default();
    for client in wanted {
        if there.iter().any(|row| row.api_key == client.key) {
            continue;
        }
        let modules = client.modules.to_names();
        let new = NewPartnerKey {
            organization_id: client.organization_id,
            name: &client.name,
            api_key: &client.key,
            mode: client.mode.as_str(),
            modules: modules.as_deref(),
            client_id: None,
            secret: clients.seal(tx, &client.secret).await?,
        };
        // Another import may have stored it meanwhile. The comparison says whether it is the same.
        if let Some(id) = partner_keys::create(tx, new, ACTOR).await? {
            let details = json!({ "mode": client.mode, "modules": modules });
            partner_keys::record(tx, id, "imported", ACTOR, details).await?;
            import.added.push(client.key.clone());
        }
    }

    let there = partner_keys::stored(tx, &keys).await?;
    let there: HashMap<&str, &Stored> = there.iter().map(|row| (&*row.api_key, row)).collect();
    let mut other = BTreeMap::new();
    for client in wanted {
        let differences = match there.get(&*client.key) {
            None => vec!["not stored"],
            Some(row) if row.is_edited && !row.is_developer => {
                import.kept.push(client.key.clone());
                continue;
            }
            Some(row) => differences(clients, client, row),
        };
        if !differences.is_empty() {
            other.insert(&client.key, differences);
        } else if !import.added.contains(&client.key) {
            import.unchanged.push(client.key.clone());
        }
    }
    if !other.is_empty() {
        let other = other
            .iter()
            .map(|(key, fields)| format!("{key} ({})", fields.join(", ")));
        let other = other.collect::<Vec<_>>().join("; ");
        let message = format!(
            "nothing was imported: the table already holds these keys with other values than API_CLIENTS: {other}"
        );
        return Err(ConfigError(message).into());
    }

    let live = wanted.iter().filter(|client| client.mode == Mode::Live);
    let live: Vec<String> = live.map(|client| client.key.clone()).collect();
    import.without_client = partner_keys::without_client(tx, &live).await?;
    Ok(import)
}

/// The fields in which the table says something else. Never a value.
fn differences(clients: &Clients, wanted: &Client, stored: &Stored) -> Vec<&'static str> {
    let secret = clients.unseal(&stored.secret_nonce, &stored.secret_ciphertext);
    let wanted_modules = wanted.modules.to_names().unwrap_or_default();
    let is_same_set = BTreeSet::from_iter(&wanted_modules) == BTreeSet::from_iter(&stored.modules);
    let fields = [
        ("secret not readable", secret.is_none()),
        ("secret", secret.is_some_and(|secret: Secret| secret != wanted.secret)),
        ("mode", stored.mode != wanted.mode.as_str()),
        ("name", stored.name != wanted.name),
        ("organization", stored.organization_id != wanted.organization_id),
        ("modules", !is_same_set),
        ("belongs to a developer account", stored.is_developer),
        ("disabled", !stored.is_active),
    ];
    fields
        .into_iter()
        .filter(|(_, differs)| *differs)
        .map(|(name, _)| name)
        .collect()
}

/// Says in the log that the variable is still set though nobody reads it, and which of its keys the table lacks: their
/// partners are refused.
pub async fn report_left_over(raw: &str) {
    if raw.trim().is_empty() {
        return;
    }
    let keys: Vec<String> = match ClientRecord::parse_all(raw) {
        Ok(records) => records.into_iter().map(|record| record.client.key).collect(),
        Err(error) => {
            tracing::warn!(%error, "API_CLIENTS is set and no longer read. It cannot be read either");
            return;
        }
    };
    match partner_keys::missing(&keys).await {
        Ok(missing) if missing.is_empty() => {
            tracing::warn!("API_CLIENTS is set and no longer read. The database has every key in it");
        }
        Ok(missing) => tracing::error!(
            ?missing,
            "API_CLIENTS is set and no longer read, and the database lacks some of its keys, so their partners are \
             refused: run partner-keys:import"
        ),
        Err(error) => {
            tracing::warn!(%error, "API_CLIENTS is set and no longer read. Its keys could not be compared");
        }
    }
}
