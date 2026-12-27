//! Further logins at a supplier. Who an account is for is chosen where the [access](crate::access) of a client or an
//! agency is changed, never here.

use std::collections::BTreeMap;

use abeds_auth::internal::Operator;
use abeds_db::supplier_accounts::{self, Account, AccountChange, NewAccount, Unbound};
use abeds_db::supplier_profiles::{self, Profile};
use abeds_db::suppliers::{self, Entry};
use abeds_db::{Error, Result};
use abeds_foundation::error::ApiError;
use jiff::Timestamp;
use laravel::db;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Registry, Secret, invalid, refused};

const MAX_CODE: usize = 64;
const MAX_NAME: usize = 200;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct NewAccountForm {
    pub code: String,
    pub name: String,
    /// Missing for an enabled one.
    pub enabled: Option<bool>,
    pub secret: Option<Value>,
    /// Missing when the supplier has only one profile that takes accounts.
    pub adapter_id: i64,
}

/// What an account can be changed in. Credentials are replaced as a whole, and stay when they are missing, as `enabled`
/// does: new credentials must not switch an account on.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct AccountForm {
    pub name: String,
    pub enabled: Option<bool>,
    pub secret: Option<Value>,
}

/// An account without its credentials.
#[derive(Debug, Serialize)]
pub struct AccountView {
    pub id: i64,
    pub supplier_id: i64,
    pub supplier_code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supplier_name: Option<String>,
    pub adapter_id: i64,
    pub adapter_code: String,
    pub code: String,
    pub name: String,
    pub enabled: bool,
    /// The names of the credentials' fields. Empty when they cannot be opened with our key.
    pub secret_keys: Vec<String>,
    pub secret_key_version: i32,
    pub client: Option<Named>,
    pub retail_agency: Option<Named>,
    /// Whether the connection of the account works. Always `null`: no connection is built here.
    pub runtime: Option<bool>,
    pub updated_by: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Debug, Serialize)]
pub struct Named {
    pub id: i64,
    pub name: String,
}

/// The accounts of one supplier.
#[derive(Debug, Serialize)]
pub struct AccountPage {
    accounts: Vec<AccountView>,
    /// Who may be served by the supplier and has no account there. The supplier is closed for them.
    unbound_subjects: Vec<Unbound>,
}

/// The accounts of every supplier.
#[derive(Debug, Serialize)]
pub struct AllAccounts {
    accounts: Vec<AccountView>,
    unbound_subjects: Vec<UnboundAt>,
}

#[derive(Debug, Serialize)]
struct UnboundAt {
    supplier_id: i64,
    supplier_code: String,
    supplier_name: String,
    subjects: Vec<Unbound>,
}

impl Registry {
    pub async fn accounts(&self, operator: &Operator, supplier_id: i64) -> Result<AccountPage> {
        self.supplier_with_accounts(operator, supplier_id).await?;
        let organization_id = operator.organization_id;
        let accounts = supplier_accounts::of_organization(organization_id, Some(supplier_id)).await?;
        Ok(AccountPage {
            accounts: accounts.into_iter().map(|account| self.view(account)).collect(),
            unbound_subjects: supplier_accounts::unbound(organization_id, Some(supplier_id)).await?,
        })
    }

    pub async fn all_accounts(&self, operator: &Operator) -> Result<AllAccounts> {
        let organization_id = operator.organization_id;
        let mut accounts = supplier_accounts::of_organization(organization_id, None).await?;
        accounts.sort_by_cached_key(|account| {
            let supplier = (account.supplier_name.to_lowercase(), account.supplier_code.clone());
            (supplier, account.code.clone())
        });

        let mut unbound_subjects: Vec<UnboundAt> = Vec::new();
        for account in &accounts {
            if unbound_subjects
                .last()
                .is_none_or(|last| last.supplier_id != account.supplier_id)
            {
                unbound_subjects.push(UnboundAt {
                    supplier_id: account.supplier_id,
                    supplier_code: account.supplier_code.clone(),
                    supplier_name: account.supplier_name.clone(),
                    subjects: Vec::new(),
                });
            }
        }
        for unbound in supplier_accounts::unbound(organization_id, None).await? {
            let at = unbound_subjects
                .iter_mut()
                .find(|at| at.supplier_id == unbound.supplier_id);
            if let Some(at) = at {
                at.subjects.push(unbound);
            }
        }

        let named = |account: Account| AccountView {
            supplier_name: Some(account.supplier_name.clone()),
            ..self.view(account)
        };
        Ok(AllAccounts {
            accounts: accounts.into_iter().map(named).collect(),
            unbound_subjects,
        })
    }

    pub async fn create_account(
        &self,
        operator: &Operator,
        supplier_id: i64,
        form: NewAccountForm,
    ) -> Result<AccountView> {
        let supplier = self.supplier_with_accounts(operator, supplier_id).await?;
        let profiles = supplier_profiles::of_supplier(supplier_id).await?;
        let adapter_id = if form.adapter_id == 0 {
            let mut takers = profiles.iter().filter(|profile| profile.takes_accounts);
            match (takers.next(), takers.next()) {
                (Some(only), None) => only.adapter_id,
                _ => {
                    let message = "adapter_id is required unless the supplier has exactly one profile whose adapter takes \
                                   accounts";
                    return Err(invalid("adapter_id", message));
                }
            }
        } else {
            form.adapter_id
        };

        let code = form.code.trim().to_lowercase();
        let is_code = (1..=MAX_CODE).contains(&code.len())
            && code
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-'));
        if !is_code {
            return Err(unusable());
        }
        let name = check_name(&form.name)?;
        let profile = profiles.iter().find(|profile| profile.adapter_id == adapter_id);
        let profile = profile.ok_or_else(missing)?;
        if !profile.takes_accounts {
            let message = "the supplier's profile for this adapter does not take accounts";
            return Err(invalid("adapter_id", message));
        }

        let account = NewAccount {
            supplier_id,
            adapter_id,
            code,
            name,
            enabled: form.enabled.unwrap_or(true),
            credentials: {
                let secret = check_secret(form.secret.unwrap_or_default())?;
                self.check_login(operator, &supplier, profile, &secret).await?;
                self.seal(&serde_json::to_vec(&secret)?, 1)
            },
        };
        let id = supplier_accounts::create(&account, &operator.name)
            .await
            .map_err(|error| {
                if db::is_unique_violation(&error) {
                    refused(ApiError::conflict(
                        "an account with this code already exists for the supplier",
                    ))
                } else {
                    error
                }
            })?;
        self.saved(id).await
    }

    pub async fn update_account(
        &self,
        operator: &Operator,
        supplier_id: i64,
        id: i64,
        form: AccountForm,
    ) -> Result<AccountView> {
        let supplier = self.supplier_with_accounts(operator, supplier_id).await?;
        let name = check_name(&form.name)?;
        let mut credentials = None;
        if let Some(secret) = form.secret {
            let secret = check_secret(secret)?;
            let account = supplier_accounts::find(id).await?;
            let account = account
                .filter(|account| account.supplier_id == supplier_id)
                .ok_or_else(missing)?;
            let profiles = supplier_profiles::of_supplier(supplier_id).await?;
            let mut profiles = profiles.iter();
            if let Some(profile) = profiles.find(|profile| profile.adapter_id == account.adapter_id) {
                self.check_login(operator, &supplier, profile, &secret).await?;
            }
            credentials = Some(self.seal(&serde_json::to_vec(&secret)?, 1));
        }
        let change = AccountChange {
            name,
            enabled: form.enabled,
            credentials,
        };
        if !supplier_accounts::update(supplier_id, id, &change, &operator.name).await? {
            return Err(missing());
        }
        self.saved(id).await
    }

    /// An account that was written. Searches must know it at once: a supplier is closed for whoever has a disabled one.
    async fn saved(&self, id: i64) -> Result<AccountView> {
        self.reload_access().await;
        let account = supplier_accounts::find(id).await?;
        account.map(|account| self.view(account)).ok_or_else(missing)
    }

    /// Refuses credentials that are no second login: the bookings of the account would run over the main one.
    ///
    /// As long as the profile is not in use there is nothing to compare with, and an account can be prepared for it.
    async fn check_login(&self, operator: &Operator, supplier: &Entry, profile: &Profile, own: &Secret) -> Result<()> {
        if !profile.enabled || supplier.status != "active" {
            return Ok(());
        }
        let main = self.main_login(operator, supplier.id, profile.adapter_id).await?;
        let main = main.unwrap_or_default();
        let account = login(own, &main);
        let [name, password, _] = account;
        if name.is_empty() || password.is_empty() {
            return Err(invalid("secret", "the account needs a login and password"));
        }
        if account == login(&main, &main) {
            let message = "the account's credentials are the same as the main profile's";
            return Err(invalid("secret", message));
        }
        Ok(())
    }

    async fn supplier_with_accounts(&self, operator: &Operator, id: i64) -> Result<Entry> {
        let supplier = suppliers::find(operator.organization_id, id).await?;
        supplier.ok_or_else(missing)
    }

    fn view(&self, account: Account) -> AccountView {
        let named = |id: Option<i64>, name: Option<String>| {
            id.map(|id| Named {
                id,
                name: name.unwrap_or_default(),
            })
        };
        let secret = self.sealer.open_parts(&account.nonce, &account.ciphertext).ok();
        let secret = secret.and_then(|plain| serde_json::from_slice::<BTreeMap<String, Value>>(&plain).ok());
        AccountView {
            id: account.id,
            supplier_id: account.supplier_id,
            supplier_code: account.supplier_code,
            supplier_name: None,
            adapter_id: account.adapter_id,
            adapter_code: account.adapter_code,
            code: account.code,
            name: account.name,
            enabled: account.enabled,
            secret_keys: secret.unwrap_or_default().into_keys().collect(),
            secret_key_version: account.secret_key_version,
            client: named(account.client_id, account.client_name),
            retail_agency: named(account.agency_id, account.agency_name),
            runtime: None,
            updated_by: account.updated_by,
            created_at: account.created_at,
            updated_at: account.updated_at,
        }
    }
}

fn missing() -> Error {
    refused(ApiError::not_found("no such supplier, adapter profile or account"))
}

fn unusable() -> Error {
    let message = "code must be 1-64 characters of a-z, 0-9, _ or -; name 1-200 characters; secret a JSON object of string \
                   values with at least one non-blank value";
    invalid("account", message)
}

fn check_name(name: &str) -> Result<String> {
    let name = name.trim();
    if (1..=MAX_NAME).contains(&name.len()) {
        Ok(name.to_owned())
    } else {
        Err(unusable())
    }
}

/// The credentials of an account: named texts, one of them with something in it.
fn check_secret(secret: Value) -> Result<Secret> {
    let secret: Secret = serde_json::from_value(secret).map_err(|_| unusable())?;
    let are_named = secret.keys().all(|name| !name.trim().is_empty());
    if !are_named || secret.values().all(|value| value.trim().is_empty()) {
        return Err(unusable());
    }
    Ok(secret)
}

/// What a login is sent as: its name, password and customer.
type Login<'a> = [&'a str; 3];

/// How somebody signs in with `secret`, and with what `main` says where it is silent.
fn login<'a>(secret: &'a Secret, main: &'a Secret) -> Login<'a> {
    let one_of = |names: &[&str], secret: &'a Secret| {
        let mut values = names.iter().filter_map(|name| secret.get(*name));
        values.find(|value| !value.is_empty()).map(|value| &**value)
    };
    [&["email", "username", "user"][..], &["password"], &["customer_id"]].map(|names| {
        let own = one_of(names, secret);
        own.or_else(|| one_of(names, main)).unwrap_or_default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret(fields: &[(&str, &str)]) -> Secret {
        let fields = fields
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()));
        fields.collect()
    }

    #[test]
    fn an_account_signs_in_with_what_it_has_and_the_rest_of_the_main_login() {
        let main = secret(&[("email", "main"), ("password", "p"), ("customer_id", "7")]);
        assert_eq!(login(&secret(&[("username", "own")]), &main), ["own", "p", "7"]);
        // The same login under another name of its field is no second login.
        assert_eq!(login(&secret(&[("user", "main")]), &main), login(&main, &main));
        assert_eq!(login(&secret(&[("password", "p")]), &Secret::new()), ["", "p", ""]);
    }
}
