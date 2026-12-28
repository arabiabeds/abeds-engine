//! The people of an agency: who they are, what they may do and their passwords.
//!
//! An agency always keeps an active admin, or nobody could let its people in again.

use abeds_auth::password;
use abeds_auth::retail::{Permission, RetailPrincipal, Role};
use abeds_db::retail_users::{self, RetailUser};
use abeds_db::{Error, PasswordHash, Result};
use abeds_foundation::error::ApiError;
use laravel::db;
use serde::Deserialize;

use crate::{OperatorDesk, RetailService, input, no_such, reach, refused, require};

const STATUSES: [&str; 2] = ["active", "disabled"];

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct NewUser {
    pub email: String,
    pub full_name: String,
    pub password: String,
    pub role: String,
    /// The agency's when it is missing or empty.
    pub language: Option<String>,
}

/// What is missing stays as it is.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct UserChange {
    pub full_name: Option<String>,
    pub role: Option<String>,
    /// An empty one goes back to the agency's.
    pub language: Option<String>,
    pub status: Option<String>,
}

impl NewUser {
    async fn check(self) -> Result<retail_users::NewUser> {
        Ok(retail_users::NewUser {
            email: input::email("email", &self.email)?,
            full_name: input::name("full_name", &self.full_name)?,
            role: input::role(self.role)?,
            language: own_language(self.language.unwrap_or_default())?,
            password_hash: input::password(&self.password).await?,
        })
    }

    /// The first user of an agency adds the others, so nobody but an admin will do.
    pub(crate) async fn check_first(mut self) -> Result<retail_users::NewUser> {
        let admin = Role::Admin.as_str();
        if self.role.is_empty() {
            admin.clone_into(&mut self.role);
        }
        if self.role != admin {
            return Err(input::invalid("admin.role", "an agency's first user must be an admin"));
        }
        self.check().await
    }
}

fn own_language(language: String) -> Result<Option<String>> {
    if language.is_empty() {
        return Ok(None);
    }
    input::language("language", language).map(Some)
}

impl UserChange {
    fn apply(self, user: &mut RetailUser) -> Result<()> {
        if let Some(name) = self.full_name {
            user.full_name = input::name("full_name", &name)?;
        }
        if let Some(role) = self.role {
            user.role = input::role(role)?;
        }
        if let Some(language) = self.language {
            user.language = own_language(language)?;
        }
        if let Some(status) = self.status {
            if !STATUSES.contains(&&*status) {
                return Err(input::invalid("status", "status must be active or disabled"));
            }
            user.status = status;
        }
        Ok(())
    }
}

impl RetailService {
    pub async fn users(&self, who: &RetailPrincipal, agency_id: i64) -> Result<Vec<RetailUser>> {
        require(who, Permission::ManageUsers)?;
        reach(who, agency_id).await?;
        retail_users::of_agency(agency_id).await
    }

    pub async fn create_user(&self, who: &RetailPrincipal, agency_id: i64, new: NewUser) -> Result<RetailUser> {
        require(who, Permission::ManageUsers)?;
        reach(who, agency_id).await?;
        create(agency_id, new, &who.actor()).await
    }

    /// Changes a user. Nobody can change their own role or status, which is how admins lock themselves out.
    pub async fn update_user(&self, who: &RetailPrincipal, id: i64, change: UserChange) -> Result<RetailUser> {
        require(who, Permission::ManageUsers)?;
        reach_user(who, id).await?;
        if id == who.user.id && (change.role.is_some() || change.status.is_some()) {
            let message = "you cannot change your own role or status";
            return Err(refused(ApiError::forbidden(message)));
        }
        change_user(id, change, None, &who.actor()).await
    }

    pub async fn reset_password(&self, who: &RetailPrincipal, id: i64, password: &str) -> Result<()> {
        require(who, Permission::ManageUsers)?;
        reach_user(who, id).await?;
        set_password(who, id, password).await
    }

    /// Changes the user's own name and language.
    pub async fn update_me(
        &self,
        who: &RetailPrincipal,
        full_name: Option<String>,
        language: Option<String>,
    ) -> Result<RetailUser> {
        let change = UserChange {
            full_name,
            language,
            ..Default::default()
        };
        change_user(who.user.id, change, None, &who.actor()).await
    }

    /// Changes the user's own password. Whoever finds a page left open does not know the current one.
    pub async fn change_password(&self, who: &RetailPrincipal, current: &str, new: &str) -> Result<()> {
        let stored = who.user.password_hash.clone();
        if !password::verify(Some(stored), current).await? {
            return Err(input::invalid(
                "current_password",
                "the current password is not correct",
            ));
        }
        set_password(who, who.user.id, new).await
    }
}

/// The way back in for an agency whose admins have locked themselves out.
impl OperatorDesk<'_> {
    pub async fn users(&self, agency_id: i64) -> Result<Vec<RetailUser>> {
        self.reach(agency_id).await?;
        retail_users::of_agency(agency_id).await
    }

    pub async fn create_user(&self, agency_id: i64, new: NewUser) -> Result<RetailUser> {
        self.reach(agency_id).await?;
        create(agency_id, new, &self.operator.name).await
    }

    /// Changes a user, and their password unless it is empty.
    pub async fn update_user(&self, id: i64, change: UserChange, password: &str) -> Result<RetailUser> {
        let user = find(id).await?;
        self.reach(user.agency_id).await.map_err(as_no_such_user)?;
        let hash = if password.is_empty() {
            None
        } else {
            Some(input::password(password).await?)
        };
        change_user(id, change, hash, &self.operator.name).await
    }
}

/// A user of an agency that `who` can reach.
async fn reach_user(who: &RetailPrincipal, id: i64) -> Result<()> {
    let user = find(id).await?;
    reach(who, user.agency_id).await.map(drop).map_err(as_no_such_user)
}

/// The refusal must not tell that there is such a user in another agency.
fn as_no_such_user(error: Error) -> Error {
    if error.is::<ApiError>() { no_such("user") } else { error }
}

async fn set_password(who: &RetailPrincipal, id: i64, password: &str) -> Result<()> {
    let hash = input::password(password).await?;
    let changed = change_user(id, UserChange::default(), Some(hash), &who.actor()).await;
    changed.map(drop)
}

async fn create(agency_id: i64, new: NewUser, actor: &str) -> Result<RetailUser> {
    let user = new.check().await?;
    let created = db::transaction(async |tx| retail_users::create(tx, agency_id, &user, actor).await).await;
    let id = created.map_err(|error| {
        if !db::is_unique_violation(&error) {
            return error;
        }
        refused(ApiError::conflict("a user with that e-mail already exists"))
    })?;
    find(id).await
}

async fn change_user(id: i64, change: UserChange, password: Option<PasswordHash>, actor: &str) -> Result<RetailUser> {
    let may_lose_admin = change.role.is_some() || change.status.is_some();
    db::transaction(async |tx| {
        let mut user = retail_users::lock(tx, id).await?.ok_or_else(|| no_such("user"))?;
        change.apply(&mut user)?;
        if let Some(hash) = password {
            user.password_hash = hash;
        }
        retail_users::update(tx, &user, actor).await?;
        if may_lose_admin && !retail_users::has_active_admin(tx, user.agency_id).await? {
            let message = "the agency must keep at least one active admin";
            return Err(refused(ApiError::conflict(message)));
        }
        Ok(())
    })
    .await?;
    find(id).await
}

async fn find(id: i64) -> Result<RetailUser> {
    retail_users::find(id).await?.ok_or_else(|| no_such("user"))
}
