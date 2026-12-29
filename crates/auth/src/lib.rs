//! The four ways to sign in. None of them accepts another's credentials.
//!
//! ```text
//! partner    signed Authorization header   own_portal.api_credentials         /client/v1, /api/v1 and gRPC
//!            or Bearer abeds_at_...
//! portal     abeds_session cookie          own_portal.portal_users           the operator portal
//! internal   Bearer abeds_int_...          own_portal.internal_api_tokens    /internal/v1
//! retail     abeds_retail_session cookie   own_portal.retail_users           the retail site
//! ```
//!
//! - [`partner`] checks a partner's request by its [`signature`] or its [`access_token`], [`client`] holds the credentials.
//! - [`api_clients`] moves the keys of the old variable into the database.
//! - [`portal`], [`internal`] and [`retail`] each check their own surface.
//! - [`accounts`] looks after the accounts of the portal, [`developer_keys`] after the keys of its developers.
//! - [`session`], [`password`] and [`throttle`] are what portal and retail share.
//!
//! Signatures and password hashes are compared in constant time, and a refusal does not say which
//! half of a credential was wrong.

use std::fmt;
use std::sync::Arc;

use abeds_foundation::error::ApiError;

pub mod access_token;
pub mod accounts;
pub mod api_clients;
pub mod client;
pub mod developer_keys;
pub mod internal;
pub mod partner;
pub mod password;
pub mod portal;
pub mod retail;
pub mod session;
pub mod signature;
pub mod throttle;

pub use client::{Client, Clients, Mode, Module, Modules};

/// Who a request to the partner, portal or internal surface comes from. Retail has its own.
///
/// The three are kept apart instead of being flattened into one user, because the same question
/// (which organization, which modules, whose offers) has a different answer for each.
#[derive(Clone, Debug)]
pub enum Principal {
    Partner(Arc<Client>),
    Portal(portal::PortalPrincipal),
    InternalToken(internal::TokenHolder),
}

impl Principal {
    /// The organization the request acts in, or `None` for a platform owner who chose none. `None`
    /// means "no data", never "all organizations".
    #[must_use]
    pub fn organization_id(&self) -> Option<i64> {
        match self {
            Self::Partner(client) => Some(client.organization_id),
            Self::Portal(user) => user.effective_organization_id(),
            Self::InternalToken(token) => Some(token.organization_id),
        }
    }

    /// The owner of the offers, holds and bookings this principal makes. An API key cannot contain
    /// a colon, so no key can name a portal user's tenant.
    ///
    /// It is never empty: an empty tenant would be shared by everybody who has one.
    #[must_use]
    pub fn commerce_tenant(&self) -> String {
        match self {
            Self::Partner(client) => client.key.clone(),
            Self::Portal(user) => format!("portal:{}", user.username),
            Self::InternalToken(token) => token.name(),
        }
    }

    /// Who it is, in a line of the server's log.
    #[must_use]
    pub fn log_name(&self) -> String {
        match self {
            Self::Partner(client) => format!("partner:{}", client.key),
            Self::Portal(_) | Self::InternalToken(_) => self.commerce_tenant(),
        }
    }

    #[must_use]
    pub fn mode(&self) -> Mode {
        match self {
            Self::Partner(client) => client.mode,
            Self::Portal(_) | Self::InternalToken(_) => Mode::Live,
        }
    }

    /// Whether the credential includes the module. Only a partner's credential is limited to some
    /// of them. Whether the deployment has the module switched on is another question.
    #[must_use]
    pub fn has_module(&self, module: Module) -> bool {
        match self {
            Self::Partner(client) => client.modules.allow(module),
            Self::Portal(_) | Self::InternalToken(_) => true,
        }
    }
}

/// How a guard turns a request away.
#[derive(Debug)]
pub enum Refusal {
    Denied(ApiError),
    /// Answered 503: this deployment has nobody who could sign in. The error's own code stands for
    /// 500, so the status comes from this variant. A deployment without partners or without portal
    /// users is a valid one, which is why it starts and answers this.
    Disabled(ApiError),
    /// Answered 303: a browser goes to this path instead.
    Redirect(String),
}

impl From<ApiError> for Refusal {
    fn from(error: ApiError) -> Self {
        Self::Denied(error)
    }
}

/// A mistake in the environment that must stop the start.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ConfigError(pub(crate) String);

/// A value that never shows up in a log line: `Debug` hides it, and [`expose`](Self::expose) marks
/// every place that reads it. Its `==` is not constant time; compare a caller's secret with
/// `subtle`.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[secret]")
    }
}
