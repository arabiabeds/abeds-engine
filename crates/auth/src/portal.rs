//! Portal users: who they are, what they may open, and how they sign in.
//!
//! ```text
//! sign_in   throttle -> account -> password -> PortalPrincipal -> session_cookie
//! request   cookie -> signature and expiry -> account, read again -> PortalPrincipal
//! ```
//!
//! The cookie only says who somebody is. Role, organization and status come from the account's row
//! on every request, so an edit in the portal takes effect at once.
//!
//! A platform owner belongs to no organization. The one they work in is part of their session, and
//! until they choose it they reach only what needs none.

use std::collections::HashMap;

use abeds_db::portal_users::{self, SeedUser};
use abeds_foundation::error::{ApiError, Code};
use http::header::{ACCEPT, CONTENT_TYPE};
use http::{HeaderMap, Uri};
use jiff::Timestamp;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Serialize;

use crate::client::{Module, Modules, find_organization};
use crate::session::{SessionCookie, SessionKey, TTL, unescape};
use crate::throttle::{SignInRefused, Throttle};
use crate::{ConfigError, Refusal, Secret, password};

pub const BAD_CREDENTIALS: &str = "invalid username or password";
const NO_SESSION: &str = "no active portal session";

/// What a portal user may do. The names are stored with the account.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Reads. Also what a role name nobody knows is taken for, because it allows the least.
    Viewer,
    Operator,
    /// Belongs to no organization and chooses the one to work in.
    PlatformOwner,
    /// A partner's engineer: sees the API documentation and their own keys, nothing else. Their
    /// session is no credential for the partner API either; they call it with a key.
    Developer,
}

impl Role {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Viewer => "viewer",
            Self::Operator => "operator",
            Self::PlatformOwner => "platform_owner",
            Self::Developer => "developer",
        }
    }

    pub(crate) fn parse(name: &str) -> Option<Self> {
        [Self::Viewer, Self::Operator, Self::PlatformOwner, Self::Developer]
            .into_iter()
            .find(|role| role.as_str() == name)
    }
}

/// A signed-in portal user, as the database has them now. `organization_id` is `None` for a
/// platform owner and for nobody else.
#[derive(Clone, Debug)]
pub struct PortalPrincipal {
    pub username: String,
    pub role: Role,
    pub organization_id: Option<i64>,
    /// The organization a platform owner chose to work in.
    pub selected_organization_id: Option<i64>,
    pub expires_at: Timestamp,
}

impl PortalPrincipal {
    /// The organization whose data this user works with. `None` for a platform owner who has not
    /// chosen one; a choice in anybody else's session is ignored.
    #[must_use]
    pub fn effective_organization_id(&self) -> Option<i64> {
        if self.can_switch_organization() {
            self.selected_organization_id
        } else {
            self.organization_id
        }
    }

    #[must_use]
    pub fn can_switch_organization(&self) -> bool {
        self.role == Role::PlatformOwner
    }

    #[must_use]
    pub fn is_operator(&self) -> bool {
        matches!(self.role, Role::Operator | Role::PlatformOwner)
    }

    #[must_use]
    pub fn is_developer(&self) -> bool {
        self.role == Role::Developer
    }

    /// Whether this session may do what an internal token needs `scope` for.
    ///
    /// Managing users and tokens takes an operator: a viewer could otherwise make an account, or a
    /// token with every scope, and get around their own role. Other scopes are open to viewers
    /// here, and a route that writes checks the role itself.
    #[must_use]
    pub fn holds_scope(&self, scope: &str) -> bool {
        match scope {
            "users:manage" | "tokens:manage" => self.is_operator(),
            _ => !self.is_developer(),
        }
    }

    /// Whether this user may search with a client's prices.
    #[must_use]
    pub fn can_search_as(&self, enabled: &Modules) -> bool {
        self.is_operator() && self.effective_organization_id().is_some() && enabled.allow(Module::Search)
    }

    /// The screens of the portal's menu, in its order.
    ///
    /// The browser gets the finished list, so that it never works out permissions for itself. The
    /// list only decides what is shown; every route behind a screen has its own check.
    ///
    /// A module hides the screens it is the main subject of. The admin screens stay, whatever
    /// modules the deployment has, but for the two of the mapping product.
    #[must_use]
    pub fn screens(&self, enabled: &Modules) -> Vec<&'static str> {
        if self.is_developer() {
            return vec!["dev", "dev-keys"];
        }

        let operates = self.is_operator() && self.effective_organization_id().is_some();
        let maps = operates && enabled.allow(Module::SupplierMapping);
        [
            ("search", enabled.allow(Module::Search)),
            ("bookings", enabled.allow(Module::Booking)),
            ("webhooks", enabled.allow(Module::Webhooks)),
            ("admin-organizations", self.can_switch_organization()),
            ("admin", operates),
            ("admin-backoffice", operates),
            ("admin-geography", operates),
            ("admin-suppliers", operates),
            ("admin-adapters", operates),
            ("admin-mapping", maps),
            ("admin-imports", maps),
            ("admin-users", operates),
            ("admin-clients", operates),
            ("admin-sessions", operates),
            ("admin-retail", operates),
            ("dev", true),
        ]
        .into_iter()
        .filter_map(|(screen, is_shown)| is_shown.then_some(screen))
        .collect()
    }

    /// Where a browser goes after signing in with `next` in its address. `next` comes from the
    /// address bar, so only a path of this site is followed. A platform owner without a destination
    /// starts at the choice of an organization.
    #[must_use]
    pub fn landing(&self, next: &str) -> String {
        match safe_next(next) {
            Some(next) if self.is_developer() && !is_open_to_developers(next) => "/dev".to_owned(),
            Some(next) if next != "/" => next.to_owned(),
            _ if self.is_developer() => "/dev".to_owned(),
            _ if self.can_switch_organization() => "/admin/organizations".to_owned(),
            _ => "/".to_owned(),
        }
    }
}

/// The portal's sessions and sign-in.
pub struct Portal {
    key: SessionKey,
    cookie: SessionCookie,
    throttle: Throttle,
}

impl Portal {
    #[must_use]
    pub fn new(key: SessionKey, secure: bool) -> Self {
        Self {
            key,
            cookie: SessionCookie {
                name: "abeds_session",
                secure,
            },
            throttle: Throttle::default(),
        }
    }

    /// The signed-in user of a request. The account is read every time, so a disabled one is out at
    /// once; when it cannot be read, nobody is signed in.
    pub async fn principal(&self, headers: &HeaderMap, now: Timestamp) -> Option<PortalPrincipal> {
        let value = self.cookie.read(headers)?;
        let session = Session::open(&self.key, value)
            // The value as sent, then unescaped: a cookie may have been written either way.
            .or_else(|| Session::open(&self.key, &unescape(value)?))
            .filter(|session| now < session.expires_at)?;

        let user = portal_users::find(&session.username)
            .await
            .inspect_err(|error| tracing::error!(%error, "portal user lookup failed"))
            .ok()??;
        if !user.active {
            return None;
        }
        Some(PortalPrincipal {
            role: Role::parse(&user.role).unwrap_or(Role::Viewer),
            organization_id: user.organization_id,
            username: session.username,
            selected_organization_id: session.selected_organization_id,
            expires_at: session.expires_at,
        })
    }

    /// The check in front of every portal page and call.
    ///
    /// A page load is sent to the sign-in page and comes back afterwards; a script gets JSON,
    /// because it would take the sign-in page for its answer. A developer is kept inside `/dev`.
    pub async fn authorize(&self, headers: &HeaderMap, uri: &Uri, now: Timestamp) -> Result<PortalPrincipal, Refusal> {
        let Some(user) = self.principal(headers, now).await else {
            self.require_enabled().await?;
            if wants_json(headers) {
                return Err(ApiError::unauthorized(NO_SESSION).into());
            }
            let next = uri.path_and_query().map_or("", |path| path.as_str());
            return Err(Refusal::Redirect(login_path(next)));
        };
        if user.is_developer() && !is_open_to_developers(uri.path()) {
            return Err(if wants_json(headers) {
                developers_read_docs_only().into()
            } else {
                Refusal::Redirect("/dev".to_owned())
            });
        }
        Ok(user)
    }

    /// Refuses with 503 while no portal user is active. When the count cannot be read the portal
    /// counts as enabled: "disabled, seed a user" would be the wrong advice for a database problem.
    pub async fn require_enabled(&self) -> Result<(), Refusal> {
        let is_enabled = portal_users::any_active().await.unwrap_or_else(|error| {
            tracing::error!(%error, "portal user count failed");
            true
        });
        if is_enabled {
            return Ok(());
        }
        Err(Refusal::Disabled(ApiError::new(
            Code::Internal,
            "the operator portal is disabled: no active portal user exists. Seed one with \
             PORTAL_USERS=user:pass[:role[:organization]] and restart, then manage accounts at /admin/users.",
        )))
    }

    /// Checks a name and password, and answers with the signed-in user.
    ///
    /// The outer error is a failed read, the inner one a refusal. An unknown and a disabled name go
    /// through the same password check as a real one, so neither the time nor the answer gives an
    /// account away.
    pub async fn sign_in(
        &self,
        address: &str,
        username: &str,
        password: &str,
        now: Timestamp,
    ) -> laravel::Result<Result<PortalPrincipal, SignInRefused>> {
        if let Err(refused) = self.throttle.check(address, now) {
            tracing::warn!(address, "portal login throttled");
            return Ok(Err(refused));
        }

        let username = username.trim();
        let user = portal_users::find(username).await?.filter(|user| user.active);
        let hash = user.as_ref().map(|user| user.password_hash.clone());
        let is_match = password::verify(hash, password).await?;
        let Some(user) = user.filter(|_| is_match) else {
            self.throttle.failed(address, now);
            tracing::warn!(address, username, "portal login failed");
            return Ok(Err(SignInRefused::Credentials));
        };

        self.throttle.succeeded(address);
        tracing::info!(username, "portal login");
        Ok(Ok(PortalPrincipal {
            username: username.to_owned(),
            role: Role::parse(&user.role).unwrap_or(Role::Viewer),
            organization_id: user.organization_id,
            selected_organization_id: None,
            expires_at: now + TTL,
        }))
    }

    /// The `Set-Cookie` header of a user's session, after signing in or choosing an organization.
    /// Choosing one keeps the expiry, so it does not make a session longer.
    #[must_use]
    pub fn session_cookie(&self, headers: &HeaderMap, user: &PortalPrincipal) -> String {
        let session = Session {
            username: user.username.clone(),
            expires_at: user.expires_at,
            selected_organization_id: user.selected_organization_id,
        };
        self.cookie.set(headers, &session.seal(&self.key), user.expires_at)
    }

    #[must_use]
    pub fn sign_out_cookie(&self, headers: &HeaderMap) -> String {
        self.cookie.clear(headers)
    }
}

/// `<username>.<expiry>.<organization or 0>.<signature>`. Names may contain dots, so it is read
/// from the right.
#[derive(Debug, PartialEq, Eq)]
pub struct Session {
    pub username: String,
    pub expires_at: Timestamp,
    pub selected_organization_id: Option<i64>,
}

impl Session {
    #[must_use]
    pub fn seal(&self, key: &SessionKey) -> String {
        key.seal(&format!(
            "{}.{}.{}",
            self.username,
            self.expires_at.as_second(),
            self.selected_organization_id.unwrap_or(0)
        ))
    }

    /// Reads a session whatever its expiry; the caller checks that. The organization is missing in
    /// older ones, so the form with one is tried first and the shorter one after it. The signature
    /// covers the whole payload: nobody can turn one form into the other.
    #[must_use]
    pub fn open(key: &SessionKey, value: &str) -> Option<Self> {
        let (head, last) = key.open(value)?.rsplit_once('.').filter(|(head, _)| !head.is_empty())?;
        let last: i64 = last.parse().ok()?;
        let with_organization = head
            .rsplit_once('.')
            .filter(|(username, _)| !username.is_empty() && last >= 0)
            .and_then(|(username, expiry)| Some((username, expiry.parse().ok()?, last)));
        let (username, expiry, organization) = with_organization.unwrap_or((head, last, 0));
        Some(Self {
            username: username.to_owned(),
            expires_at: Timestamp::from_second(expiry).ok()?,
            selected_organization_id: (organization > 0).then_some(organization),
        })
    }
}

/// One record of `PORTAL_USERS`: `username:password[:role[:organization]]`. They seed an empty
/// table; after that the accounts are managed in the portal.
///
/// Without a role the user is a viewer, without an organization they belong to `abeds`.
#[derive(Clone, Debug)]
pub struct UserRecord {
    pub username: String,
    pub password: Secret,
    pub role: Role,
    /// The slug of the user's organization.
    pub organization: String,
}

impl UserRecord {
    /// Reads the `,`-separated records. A password can therefore hold neither a comma nor a colon.
    pub fn parse_all(raw: &str) -> Result<Vec<Self>, ConfigError> {
        raw.split(',')
            .map(str::trim)
            .filter(|record| !record.is_empty())
            .filter_map(|record| Self::parse(record).transpose())
            .collect()
    }

    /// `None` for a record without a name or a password, which configures nobody. The password is
    /// taken as written: only the spaces around the whole record are gone.
    fn parse(record: &str) -> Result<Option<Self>, ConfigError> {
        let fields: Vec<&str> = record.split(':').collect();
        let [username, password, rest @ ..] = fields.as_slice() else {
            return Ok(None);
        };
        let username = username.trim();
        if rest.len() > 2 {
            return Err(ConfigError(format!(
                "PORTAL_USERS entry for user {username:?} has too many fields"
            )));
        }
        if username.is_empty() || password.is_empty() {
            return Ok(None);
        }

        let role = rest.first().map_or(Ok(Role::Viewer), |role| {
            Role::parse(&role.trim().to_ascii_lowercase()).ok_or_else(|| {
                ConfigError(format!(
                    "PORTAL_USERS entry for user {username:?} has an unrecognized role (want \"operator\", \
                     \"viewer\", \"platform_owner\" or \"developer\"); if this was meant to be part of the password, \
                     the password must not contain a literal ':'"
                ))
            })
        })?;
        let organization = rest.get(1).map_or("abeds", |slug| slug.trim());
        if organization.is_empty() {
            return Err(ConfigError(format!(
                "PORTAL_USERS entry for user {username:?} has an empty Organization slug"
            )));
        }
        Ok(Some(Self {
            username: username.to_owned(),
            password: Secret::new(*password),
            role,
            organization: organization.to_owned(),
        }))
    }
}

/// Creates the configured users when no account is active yet. Answers how many it created.
///
/// The organizations are looked up first, so a misspelled one stops the start even when there is
/// nothing to create. With an active account the records do nothing: a restart never undoes what
/// was changed in the portal.
pub async fn seed(records: &[UserRecord], slugs: &HashMap<String, i64>) -> laravel::Result<u64> {
    let mut users = Vec::with_capacity(records.len());
    for record in records {
        let owner = format!("PORTAL_USERS entry for user {:?}", record.username);
        let organization_id = find_organization(slugs, &record.organization, &owner)?;
        users.push((record, organization_id));
    }
    if users.is_empty() || portal_users::any_active().await? {
        return Ok(0);
    }

    // Hashing takes long, so it is done before the transaction opens.
    let mut seeds = Vec::with_capacity(users.len());
    for (record, organization_id) in users {
        let password = record.password.clone();
        seeds.push(SeedUser {
            username: record.username.clone(),
            password_hash: laravel::task::spawn_blocking(move || password::hash(password.expose())).await?,
            role: record.role.as_str(),
            organization_id: (record.role != Role::PlatformOwner).then_some(organization_id),
        });
    }
    laravel::db::transaction(async |tx| portal_users::seed(tx, seeds).await).await
}

#[must_use]
pub fn developers_read_docs_only() -> ApiError {
    ApiError::forbidden(
        "developer accounts can open the API documentation, the downloads and their own API keys only; call the API \
         with your API key",
    )
}

#[must_use]
pub fn operators_only() -> ApiError {
    ApiError::forbidden(
        "this route is available to operator portal sessions only; the signed-in account has the viewer role",
    )
}

fn is_open_to_developers(path: &str) -> bool {
    path == "/dev" || path.starts_with("/dev/")
}

/// Whether the caller is a script rather than a page load. A browser's page load accepts
/// `text/html`, so that word outweighs a JSON type next to it.
#[must_use]
pub fn wants_json(headers: &HeaderMap) -> bool {
    let header = |name| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_ascii_lowercase()
    };
    if headers
        .get("x-requested-with")
        .is_some_and(|value| value == "XMLHttpRequest")
    {
        return true;
    }
    if header(CONTENT_TYPE).contains("application/json") {
        return true;
    }
    let accept = header(ACCEPT);
    !accept.contains("text/html") && accept.contains("application/json")
}

/// The sign-in page, coming back to `next` afterwards. An unsafe `next` is dropped.
#[must_use]
pub fn login_path(next: &str) -> String {
    const ESCAPED: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');
    let next = safe_next(next).unwrap_or_default();
    format!("/login?next={}", utf8_percent_encode(next, ESCAPED))
}

/// A path of this site, or `None` for anything a browser could read as another one.
///
/// `//host` is an address without a scheme. Browsers also turn `\` into `/` and drop control
/// characters, so `/\host` and `/<tab>/host` lead to the same place.
#[must_use]
pub fn safe_next(next: &str) -> Option<&str> {
    let is_safe = next.len() <= 512
        && next.starts_with('/')
        && !next.starts_with("//")
        && !next.contains(|c: char| c <= ' ' || c == '\u{7f}' || c == '\\');
    is_safe.then_some(next)
}
