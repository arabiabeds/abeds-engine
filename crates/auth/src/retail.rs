//! Retail users: agencies' own staff, in their own table and with their own cookie.
//!
//! The table, the cookie's name, the signing key and the count of failed sign-ins are all separate
//! from the portal's, so no portal account opens the retail site and no retail account the portal.
//!
//! What a user may do is a [`Permission`]; a [`Role`] is a fixed set of them. Code asks for the
//! permission and never for the role, so a new role is one more list.

use std::fmt;

use abeds_db::retail_users::{self, RetailUser};
use http::HeaderMap;
use jiff::Timestamp;
use serde::Serialize;

use crate::password;
use crate::session::{SessionCookie, SessionKey, TTL};
use crate::throttle::{SignInRefused, Throttle};

pub const BAD_CREDENTIALS: &str = "invalid e-mail or password";
/// The languages the retail site has texts for.
pub const LANGUAGES: [&str; 2] = ["en", "tr"];

/// The names are stored with the user and shown by the interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Admin,
    Operations,
    Accounting,
    Viewer,
    /// Sees only the bookings they made themselves.
    SalesAgent,
}

/// What the interface gets by name to decide what to show, and the server checks on every call.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    Search,
    Book,
    Cancel,
    Modify,
    /// Every booking of the agency. Somebody with only `ViewOwnBookings` sees their own.
    ViewAllBookings,
    ViewOwnBookings,
    ViewFinance,
    Export,
    PayWithCredit,
    ManageUsers,
    ManageSubagencies,
    SetCommission,
    /// Raise a dispute and add to it. Reading one follows the two permissions to view bookings.
    Dispute,
}

impl fmt::Display for Permission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.serialize(f)
    }
}

impl Role {
    pub const ALL: [Self; 5] = [
        Self::Admin,
        Self::Operations,
        Self::Accounting,
        Self::Viewer,
        Self::SalesAgent,
    ];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Admin => "admin",
            Self::Operations => "operations",
            Self::Accounting => "accounting",
            Self::Viewer => "viewer",
            Self::SalesAgent => "sales_agent",
        }
    }

    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|role| role.as_str() == name)
    }

    /// In the order the interface lists them.
    #[must_use]
    pub fn permissions(self) -> &'static [Permission] {
        use Permission::*;
        match self {
            Self::Admin => &[
                Search,
                Book,
                Cancel,
                Modify,
                ViewAllBookings,
                ViewOwnBookings,
                ViewFinance,
                Export,
                PayWithCredit,
                ManageUsers,
                ManageSubagencies,
                SetCommission,
                Dispute,
            ],
            Self::Operations => &[
                Search,
                Book,
                Cancel,
                Modify,
                ViewAllBookings,
                ViewOwnBookings,
                PayWithCredit,
                Dispute,
            ],
            Self::Accounting => &[ViewAllBookings, ViewOwnBookings, ViewFinance, Export],
            Self::Viewer => &[ViewAllBookings, ViewOwnBookings],
            Self::SalesAgent => &[Search, Book, ViewOwnBookings, PayWithCredit, Dispute],
        }
    }

    #[must_use]
    pub fn can(self, permission: Permission) -> bool {
        self.permissions().contains(&permission)
    }
}

/// A signed-in retail user.
#[derive(Clone, Debug)]
pub struct RetailPrincipal {
    pub user: RetailUser,
    pub role: Role,
}

/// See [`RetailPrincipal::commerce_tenant`]. For an agency's booking that somebody else looks at.
#[must_use]
pub fn commerce_tenant(agency_id: i64) -> String {
    format!("retail:agency:{agency_id}")
}

impl RetailPrincipal {
    /// The user as somebody who works here now. `None` for one who may not sign in, or whose stored role nobody knows.
    #[must_use]
    pub fn of(user: RetailUser) -> Option<Self> {
        let role = Role::parse(&user.role)?;
        user.may_sign_in().then_some(Self { user, role })
    }

    #[must_use]
    pub fn can(&self, permission: Permission) -> bool {
        self.role.can(permission)
    }

    /// The user's own language, or else the agency's. A stored language without texts counts as
    /// none.
    #[must_use]
    pub fn language(&self) -> &str {
        self.user
            .language
            .as_deref()
            .filter(|language| LANGUAGES.contains(language))
            .unwrap_or(&self.user.agency_language)
    }

    /// Whose offers and bookings the agency's are. Everybody of an agency shares them, and nobody else sees them.
    #[must_use]
    pub fn commerce_tenant(&self) -> String {
        commerce_tenant(self.user.agency_id)
    }

    /// The name written next to what this user changes.
    #[must_use]
    pub fn actor(&self) -> String {
        format!("retail:{}", self.user.email)
    }
}

/// The retail site's sessions and sign-in.
pub struct Retail {
    key: SessionKey,
    cookie: SessionCookie,
    throttle: Throttle,
}

impl Retail {
    /// `key` is the portal's; retail signs with one derived from it. A portal cookie's value under
    /// this cookie's name therefore opens nothing, and the other way around.
    #[must_use]
    pub fn new(key: &SessionKey, secure: bool) -> Self {
        Self {
            key: key.derive("abeds-retail-session-v1"),
            cookie: SessionCookie {
                name: "abeds_retail_session",
                secure,
            },
            throttle: Throttle::default(),
        }
    }

    /// The signed-in user of a request, read every time: a disabled user, or one below a suspended
    /// agency, is out at once. A stored role nobody knows signs nobody in.
    pub async fn principal(&self, headers: &HeaderMap, now: Timestamp) -> Option<RetailPrincipal> {
        let id = self.user_id(self.cookie.read(headers)?, now)?;
        let user = retail_users::find(id)
            .await
            .inspect_err(|error| tracing::error!(%error, "retail session user lookup failed"))
            .ok()??;
        RetailPrincipal::of(user)
    }

    /// Whether the request brings a session, of whatever worth.
    #[must_use]
    pub fn has_session(&self, headers: &HeaderMap) -> bool {
        self.cookie.read(headers).is_some()
    }

    /// Checks an e-mail and password, and answers with the user's id.
    ///
    /// Unknown, wrong, disabled and suspended get one refusal, after the same work. Whether an
    /// account is suspended is nothing to tell somebody who has not proved it is theirs.
    pub async fn sign_in(
        &self,
        address: &str,
        email: &str,
        password: &str,
        now: Timestamp,
    ) -> laravel::Result<Result<i64, SignInRefused>> {
        if let Err(refused) = self.throttle.check(address, now) {
            return Ok(Err(refused));
        }

        let user = retail_users::find_by_email(email).await?;
        let hash = user.as_ref().map(|user| user.password_hash.clone());
        let is_match = password::verify(hash, password).await?;
        let Some(user) = user.filter(|user| is_match && user.may_sign_in()) else {
            self.throttle.failed(address, now);
            tracing::warn!(address, email, "retail login failed");
            return Ok(Err(SignInRefused::Credentials));
        };

        self.throttle.succeeded(address);
        // The time of the last sign-in is for information; failing to write it refuses nobody.
        if let Err(error) = retail_users::touch_login(user.id).await {
            tracing::warn!(user.id, %error, "retail login time not recorded");
        }
        tracing::info!(user.id, user.agency_id, "retail login");
        Ok(Ok(user.id))
    }

    #[must_use]
    pub fn session_cookie(&self, headers: &HeaderMap, user_id: i64, now: Timestamp) -> String {
        let expires = now + TTL;
        self.cookie.set(headers, &self.seal(user_id, expires), expires)
    }

    #[must_use]
    pub fn sign_out_cookie(&self, headers: &HeaderMap) -> String {
        self.cookie.clear(headers)
    }

    /// `<user id>.<expiry>.<signature>`
    #[must_use]
    pub fn seal(&self, user_id: i64, expires: Timestamp) -> String {
        self.key.seal(&format!("{user_id}.{}", expires.as_second()))
    }

    /// The user a session value is for, while it lasts.
    #[must_use]
    pub fn user_id(&self, value: &str, now: Timestamp) -> Option<i64> {
        let (id, expiry) = self.key.open(value)?.split_once('.')?;
        let expiry: i64 = expiry.parse().ok()?;
        id.parse().ok().filter(|id| *id > 0 && now.as_second() < expiry)
    }
}
