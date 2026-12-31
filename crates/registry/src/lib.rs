//! The suppliers of an organization, as our own staff looks after them.
//!
//! ```text
//! suppliers   who they are, what they can do, and how we pay them
//! profiles    how each is reached: the protocol, the address and the sealed credentials
//! accounts    further logins at a supplier, for the bookings of one client or agency
//! access      which suppliers a client or an agency may be served, and through which account
//! ```
//!
//! Nothing here talks to a supplier. The Go service checks credentials by building the connection that will use them;
//! that part stays with the connections themselves, and here a profile is only checked for what is plainly missing.
//!
//! Everything is about one organization, that of the [`Operator`] who asks. A supplier
//! of another one does not exist.

mod access;
mod accounts;
mod profiles;
mod suppliers;

use std::collections::BTreeMap;
use std::sync::Arc;

use abeds_auth::internal::Operator;
use abeds_db::supplier_profiles::Sealed;
use abeds_db::{Error, Result};
use abeds_foundation::error::ApiError;
use abeds_foundation::seal::Sealer;
use abeds_search::SearchService;

pub use access::{AccessForm, AccessPage};
pub use accounts::{AccountForm, AccountPage, AccountView, AllAccounts, NewAccountForm};
pub use profiles::ProfileForm;
pub use suppliers::{SupplierDetail, SupplierForm};

/// Looks after the suppliers. One per process.
pub struct Registry {
    search: Arc<SearchService>,
    sealer: Sealer,
}

/// The fields of a login by name.
type Secret = BTreeMap<String, String>;

impl Registry {
    #[must_use]
    pub fn new(search: Arc<SearchService>, sealer: Sealer) -> Self {
        Self { search, sealer }
    }

    fn seal(&self, secret: &[u8], key_version: i32) -> Sealed {
        let (nonce, ciphertext) = self.sealer.seal_parts(secret);
        Sealed {
            ciphertext,
            nonce,
            key_version,
        }
    }

    /// Lets a change count for searches at once, and answers whether it does. The tick tries again, so a failure is no
    /// reason to tell somebody that their change was not saved.
    async fn reload_access(&self) -> bool {
        let reloaded = self.search.reload_access().await;
        if let Err(error) = &reloaded {
            tracing::error!(%error, "what tenants may be served could not be read again after a change");
        }
        reloaded.is_ok()
    }
}

fn refused(error: ApiError) -> Error {
    Error::new(error.code.status(), error)
}

fn invalid(field: &str, message: impl Into<String>) -> Error {
    refused(ApiError::invalid(message).with_field(field))
}

/// For what a platform owner must not do in our first organization only because they chose none.
fn require_organization(operator: &Operator, before: &str) -> Result<()> {
    if operator.has_chosen {
        return Ok(());
    }
    let message = format!("select an Organization context before {before}");
    Err(refused(ApiError::forbidden(message)))
}

fn no_such(what: &str) -> Error {
    refused(ApiError::not_found(format!("no such {what}")))
}
