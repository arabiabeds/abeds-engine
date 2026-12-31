//! The accounts of the portal, as its operators look after them.
//!
//! ```text
//! platform owner   every account; the list shows the owners and the users of the organization they work in
//! anybody else     the users of their organization; no other account exists for them
//! ```
//!
//! The rule is checked on the locked row, in the transaction that changes it. The last account that can sign in is never
//! disabled or deleted, because nobody could make another one then.

use std::sync::Arc;

use abeds_db::portal_users::{self, Account, NewAccount, Standing};
use abeds_db::{Error, Result};
use abeds_foundation::error::ApiError;
use abeds_foundation::seal::Sealer;
use laravel::db;
use serde::Deserialize;

use crate::developer_keys::DeveloperKey;
use crate::internal::Operator;
use crate::portal::{PortalPrincipal, Role};
use crate::{Clients, developer_keys, password};

const LONGEST_NAME: usize = 64;
const SHORTEST_PASSWORD: usize = 12;
const ACTIVE: &str = "active";
const STATUSES: [&str; 2] = [ACTIVE, "disabled"];

/// Looks after the accounts. One per process.
pub struct Accounts {
    clients: Arc<Clients>,
    sealer: Sealer,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct AccountForm {
    pub username: String,
    pub password: String,
    pub role: String,
    /// The organization of the operator when it is missing. A platform owner has none.
    pub organization_id: Option<i64>,
}

/// What is missing stays as it is.
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct AccountChange {
    pub role: Option<String>,
    pub organization_id: Option<i64>,
    pub status: Option<String>,
}

impl Accounts {
    #[must_use]
    pub fn new(clients: Arc<Clients>, sealer: Sealer) -> Self {
        Self { clients, sealer }
    }

    pub async fn list(&self, operator: &Operator) -> Result<Vec<Account>> {
        portal_users::list(operator.organization_id, operator.is_platform_owner()).await
    }

    pub async fn create(&self, operator: &Operator, form: &AccountForm) -> Result<Account> {
        let username = form.username.trim();
        if username.is_empty() {
            return Err(invalid("username", "username is required"));
        }
        if username.chars().count() > LONGEST_NAME {
            return Err(invalid("username", "username is at most 64 characters"));
        }
        let role = role(form.role.trim(), operator)?;
        check_password(&form.password)?;
        let organization_id = match role {
            Role::PlatformOwner => None,
            _ => Some(form.organization_id.unwrap_or(operator.organization_id)),
        };
        if organization_id.is_some_and(|id| id != operator.organization_id) && !operator.is_platform_owner() {
            return Err(forbidden("a user can only be created in the selected Organization"));
        }

        let new = NewAccount {
            username,
            password_hash: password::make(&form.password).await?,
            role: role.as_str(),
            organization_id,
        };
        let id = portal_users::create(new, &operator.name).await.map_err(|error| {
            if db::is_unique_violation(&error) {
                return refused(ApiError::conflict("that username already exists"));
            }
            no_organization(error)
        })?;
        if let (Role::Developer, Some(organization_id)) = (role, organization_id) {
            self.give_key(id, organization_id, username, &operator.name).await;
        }
        portal_users::account(id).await?.ok_or_else(no_such_account)
    }

    /// Changes the role, the organization or the status. The keys of a disabled developer stop working with it, which a
    /// request that is dropped in the middle must not prevent: let it run [to the end](abeds_db::to_the_end).
    pub async fn update(&self, operator: &Operator, id: i64, change: &AccountChange) -> Result<Account> {
        let new_role = change.role.as_deref().map(|name| role(name, operator)).transpose()?;
        let is_owner = operator.is_platform_owner();
        if change.organization_id.is_some_and(|id| id != operator.organization_id) && !is_owner {
            let message = "a user can only be moved into the selected Organization";
            return Err(forbidden(message));
        }
        if change
            .status
            .as_deref()
            .is_some_and(|status| !STATUSES.contains(&status))
        {
            return Err(invalid("status", "status must be active or disabled"));
        }

        let is_active = db::transaction(async |tx| {
            let active = portal_users::lock_active(tx).await?;
            let mut standing = reach(tx, operator, id).await?;
            if let Some(role) = new_role {
                role.as_str().clone_into(&mut standing.role);
            }
            if standing.role == Role::PlatformOwner.as_str() {
                standing.organization_id = None;
            } else {
                standing.organization_id = change.organization_id.or(standing.organization_id);
                if standing.organization_id.is_none() {
                    let message = "organization_id is required to give a platform user an Organization role";
                    return Err(invalid("organization_id", message));
                }
            }
            if let Some(status) = &change.status {
                standing.status.clone_from(status);
            }
            if standing.status != ACTIVE && is_last(&active, id) {
                return Err(last_account("disabling"));
            }
            let updated = portal_users::update(tx, id, &standing, &operator.name).await;
            updated.map_err(no_organization)?;
            Ok(standing.status == ACTIVE)
        })
        .await?;
        if is_active {
            self.clients.turn().await.confirm().await;
        } else {
            self.end_keys(id).await;
        }
        portal_users::account(id).await?.ok_or_else(no_such_account)
    }

    pub async fn set_password(&self, operator: &Operator, id: i64, new: &str) -> Result<Account> {
        check_password(new)?;
        let hash = password::make(new).await?;
        db::transaction(async |tx| {
            reach(tx, operator, id).await?;
            portal_users::set_password(tx, id, hash.clone(), &operator.name).await
        })
        .await?;
        portal_users::account(id).await?.ok_or_else(no_such_account)
    }

    /// Deletes the account, and with it its keys. Let it run to the end as well.
    pub async fn delete(&self, operator: &Operator, id: i64) -> Result<()> {
        db::transaction(async |tx| {
            let active = portal_users::lock_active(tx).await?;
            reach(tx, operator, id).await?;
            if is_last(&active, id) {
                return Err(last_account("deleting"));
            }
            portal_users::delete(tx, id).await
        })
        .await?;
        self.end_keys(id).await;
        Ok(())
    }

    /// The keys of the signed-in account for the partner API. A developer without one for the test mode gets it now. A live
    /// key is given by us and never here.
    pub async fn keys(&self, user: &PortalPrincipal) -> Result<Vec<DeveloperKey>> {
        let account = portal_users::find(&user.username).await?.ok_or_else(no_such_account)?;
        if let (true, Some(organization_id)) = (user.is_developer(), account.organization_id) {
            let name = &user.username;
            if developer_keys::issue_test_key(&self.sealer, account.id, organization_id, name, name).await? {
                self.clients.turn().await.confirm().await;
            }
        }
        developer_keys::of_account(&self.sealer, account.id).await
    }

    /// A new developer finds a key for the test mode on their first visit. The account stands without it too, because that
    /// visit makes one that is missing.
    async fn give_key(&self, id: i64, organization_id: i64, name: &str, by: &str) {
        let issued = developer_keys::issue_test_key(&self.sealer, id, organization_id, name, by).await;
        if let Err(error) = issued {
            tracing::error!(%error, id, "a new developer got no test key");
        }
        self.clients.turn().await.confirm().await;
    }

    /// Refuses the keys of an account that is disabled or gone, also when they cannot be read again now.
    async fn end_keys(&self, id: i64) {
        let mut turn = self.clients.turn().await;
        turn.remove_developer(id);
        turn.confirm().await;
    }
}

/// Locks an account that the operator may change.
async fn reach(tx: &mut db::Transaction<'_>, operator: &Operator, id: i64) -> Result<Standing> {
    let standing = portal_users::lock(tx, id).await?;
    let is_theirs = |standing: &Standing| {
        operator.is_platform_owner() || standing.organization_id == Some(operator.organization_id)
    };
    standing.filter(is_theirs).ok_or_else(no_such_account)
}

/// The role of that name, which only a platform owner may give when it is theirs.
fn role(name: &str, operator: &Operator) -> Result<Role> {
    let role = Role::parse(name).ok_or_else(|| {
        let message = "role must be viewer, operator, developer, or platform_owner";
        invalid("role", message)
    })?;
    if role == Role::PlatformOwner && !operator.is_platform_owner() {
        return Err(forbidden("only a platform owner may manage platform users"));
    }
    Ok(role)
}

fn check_password(password: &str) -> Result<()> {
    if password.len() < SHORTEST_PASSWORD {
        return Err(invalid("password", "password must be at least 12 characters"));
    }
    Ok(())
}

/// Whether nobody but this account can sign in.
fn is_last(active: &[i64], id: i64) -> bool {
    active.iter().all(|other| *other == id)
}

fn last_account(what: &str) -> Error {
    let message = format!("this is the last active portal user; create another one before {what} this one");
    refused(ApiError::conflict(message))
}

fn no_organization(error: Error) -> Error {
    if db::is_foreign_key_violation(&error) {
        return invalid("organization_id", "no such organization");
    }
    error
}

fn no_such_account() -> Error {
    refused(ApiError::not_found("no such portal user"))
}

fn forbidden(message: &str) -> Error {
    refused(ApiError::forbidden(message))
}

fn invalid(field: &str, message: &str) -> Error {
    refused(ApiError::invalid(message).with_field(field))
}

fn refused(error: ApiError) -> Error {
    Error::new(error.code.status(), error)
}
