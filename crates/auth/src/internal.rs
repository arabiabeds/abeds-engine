//! Internal API tokens: `Bearer abeds_int_…`, or a portal session, on `/internal/v1/**` only.
//!
//! ```text
//! session   not a developer -> role holds the scope -> organization -> its module
//! token     known, not revoked, not expired -> organization has control_api -> module -> scope
//! ```
//!
//! A session goes first: a request that has both acts as the person. The modules here are the ones
//! an organization has in the database (`control_ui`, `control_api` and others), not the
//! [`Module`](crate::Module)s of a partner credential.

use std::collections::BTreeSet;

use abeds_db::internal_tokens::{self, NewToken};
use abeds_db::organizations;
use abeds_foundation::error::{ApiError, Code};
use http::HeaderMap;
use http::header::AUTHORIZATION;
use jiff::Timestamp;
use sha2::{Digest as _, Sha256};

use crate::portal::{Portal, PortalPrincipal, developers_read_docs_only, operators_only};
use crate::{Principal, Secret};

/// Lets a credential of another system be refused before the database is asked, and shows what a
/// leaked text is.
const PREFIX: &str = "abeds_int_";

/// A checked token.
#[derive(Clone, Debug)]
pub struct TokenHolder {
    pub id: i64,
    pub organization_id: i64,
    pub display_name: String,
    scopes: Vec<String>,
}

impl TokenHolder {
    #[must_use]
    pub fn has_scope(&self, scope: &str) -> bool {
        self.scopes.iter().any(|held| held == scope)
    }

    /// The token as the author of what it changes, and as the owner of what it books.
    #[must_use]
    pub fn name(&self) -> String {
        format!("internal-token:{}", self.id)
    }
}

/// Who works on the operator surface: one of our staff, or a program with a token.
#[derive(Clone, Debug)]
pub struct Operator {
    /// Stands in the rows they change.
    pub name: String,
    /// Whose data they work with. Anything of another one does not exist for them.
    pub organization_id: i64,
    /// `false` for a platform owner who has not said which organization they work in.
    pub has_chosen: bool,
    pub caller: Principal,
}

impl Operator {
    /// Refuses a viewer, and everybody who is none of our staff.
    pub fn of(caller: Principal) -> Result<Self, ApiError> {
        let name = match &caller {
            Principal::Portal(user) if user.is_operator() => user.username.clone(),
            Principal::InternalToken(token) => token.name(),
            Principal::Portal(_) | Principal::Partner(_) => return Err(operators_only()),
        };
        Ok(Self {
            name,
            organization_id: workplace(&caller),
            has_chosen: caller.organization_id().is_some(),
            caller,
        })
    }

    /// Whether it is a program with a token, and nobody at the portal.
    #[must_use]
    pub fn is_program(&self) -> bool {
        matches!(self.caller, Principal::InternalToken(_))
    }

    #[must_use]
    pub fn is_platform_owner(&self) -> bool {
        matches!(&self.caller, Principal::Portal(user) if user.can_switch_organization())
    }

    /// Whether they may make a token with this scope. Nobody gives away more than they have.
    #[must_use]
    pub fn may_grant(&self, scope: &str) -> bool {
        scope.is_empty()
            || match &self.caller {
                Principal::Portal(user) => user.holds_scope(scope),
                Principal::InternalToken(token) => token.has_scope(scope),
                Principal::Partner(_) => false,
            }
    }
}

/// The organization of a platform owner who has not chosen one.
const FIRST_ORGANIZATION: i64 = 1;

/// The check in front of a route for operators: [`authorize`], and a session needs the role too. A viewer passes the
/// first one, so a route that viewers may use asks only for that.
pub async fn authorize_operator(
    portal: &Portal,
    headers: &HeaderMap,
    scope: &str,
    now: Timestamp,
) -> Result<Operator, ApiError> {
    Operator::of(authorize(portal, headers, "control_api", scope, now).await?)
}

/// The organization whose data a caller of the Internal Control API sees.
#[must_use]
pub fn workplace(caller: &Principal) -> i64 {
    caller.organization_id().unwrap_or(FIRST_ORGANIZATION)
}

/// The check in front of an internal route: the organization must have `module`, and the caller
/// `scope`, which is empty for a route any caller may use.
pub async fn authorize(
    portal: &Portal,
    headers: &HeaderMap,
    module: &str,
    scope: &str,
    now: Timestamp,
) -> Result<Principal, ApiError> {
    if let Some(user) = portal.principal(headers, now).await {
        authorize_session(&user, module, scope).await?;
        return Ok(Principal::Portal(user));
    }

    let token = headers
        .get(AUTHORIZATION)
        .and_then(|header| bearer(header.to_str().ok()?))
        .ok_or_else(|| {
            ApiError::unauthorized(
                "authentication required: send an Internal API bearer token or sign in to the operator portal",
            )
        })?;
    let holder = verify(token, now)
        .await
        .map_err(|error| failed("authenticate Internal API bearer token", &error))?
        .ok_or_else(|| ApiError::unauthorized("invalid Internal API bearer token"))?;
    if !has_module(holder.organization_id, module).await?.unwrap_or(false) {
        return Err(not_entitled());
    }
    if !scope.is_empty() && !holder.has_scope(scope) {
        return Err(ApiError::forbidden(
            "this Internal API token does not have the required scope",
        ));
    }
    Ok(Principal::InternalToken(holder))
}

/// `control_ui` opens every internal route to a session, because the portal's own pages are built
/// on them. Without it the organization needs the route's module, like a token.
async fn authorize_session(user: &PortalPrincipal, module: &str, scope: &str) -> Result<(), ApiError> {
    if user.is_developer() {
        return Err(developers_read_docs_only());
    }
    if !scope.is_empty() && !user.holds_scope(scope) {
        return Err(operators_only());
    }

    let Some(organization) = user.effective_organization_id() else {
        // A platform owner reaches the routes that choose an organization without having one...
        return if user.can_switch_organization() {
            Ok(())
        } else {
            Err(no_organization())
        };
    };
    if has_module(organization, "control_ui")
        .await?
        .ok_or_else(no_organization)?
        || has_module(organization, module).await?.ok_or_else(no_organization)?
    {
        return Ok(());
    }
    Err(not_entitled())
}

/// The token's holder, or `None` when it is unknown, revoked, expired or its organization lost the
/// control API. The caller gets one refusal for all of them.
pub async fn verify(token: &str, now: Timestamp) -> laravel::Result<Option<TokenHolder>> {
    if !token.starts_with(PREFIX) {
        return Ok(None);
    }
    let Some(found) = internal_tokens::find(&digest(token)).await? else {
        return Ok(None);
    };
    let is_expired = found.expires_at.is_some_and(|expiry| now >= expiry);
    if found.revoked_at.is_some() || is_expired {
        return Ok(None);
    }
    if organizations::has_module(found.organization_id, "control_api").await? != Some(true) {
        return Ok(None);
    }
    // The update repeats the check, so a token revoked in between is refused too...
    if !internal_tokens::mark_used(found.id, now).await? {
        return Ok(None);
    }
    Ok(Some(TokenHolder {
        id: found.id,
        organization_id: found.organization_id,
        display_name: found.display_name,
        scopes: found.scopes,
    }))
}

/// Creates a token. The secret is only ever in this answer; the database keeps its digest.
///
/// Scopes are trimmed, sorted and stored once each. The text is 32 random bytes, which is why a
/// plain SHA-256 is enough for it where a password needs a slow hash.
pub async fn mint(
    organization_id: i64,
    display_name: &str,
    scopes: &[String],
    expires_at: Option<Timestamp>,
) -> laravel::Result<(Secret, internal_tokens::InternalToken)> {
    if organization_id <= 0 || display_name.trim().is_empty() {
        return Err(laravel::Error::msg(
            "an internal token needs an organization and a name",
        ));
    }
    if expires_at.is_some_and(|expiry| expiry <= Timestamp::now()) {
        return Err(laravel::Error::msg("an internal token must expire in the future"));
    }
    let token = format!("{PREFIX}{}", hex::encode(rand::random::<[u8; 32]>()));
    let scopes: BTreeSet<&str> = scopes
        .iter()
        .map(|scope| scope.trim())
        .filter(|scope| !scope.is_empty())
        .collect();
    let new = NewToken {
        organization_id,
        display_name: display_name.trim(),
        digest: &digest(&token),
        scopes: scopes.into_iter().map(str::to_owned).collect(),
        expires_at,
    };
    let stored = laravel::db::transaction(async |tx| internal_tokens::create(tx, new).await).await?;
    Ok((Secret::new(token), stored))
}

/// The token of a `Bearer` header. More than one word after the scheme is no token.
fn bearer(header: &str) -> Option<&str> {
    let (scheme, token) = header.trim().split_once(' ')?;
    let is_token = !token.is_empty() && !token.contains([' ', '\t', '\r', '\n']);
    (scheme.eq_ignore_ascii_case("Bearer") && is_token).then_some(token)
}

fn digest(token: &str) -> [u8; 32] {
    Sha256::digest(token).into()
}

/// `None` when the organization does not exist.
async fn has_module(organization_id: i64, module: &str) -> Result<Option<bool>, ApiError> {
    organizations::has_module(organization_id, module)
        .await
        .map_err(|error| failed("check Internal Control API module", &error))
}

/// Logs the cause and answers with `what` alone, which goes out to the caller.
fn failed(what: &str, error: &laravel::Error) -> ApiError {
    tracing::error!(%error, "{what}");
    ApiError::new(Code::Internal, what)
}

fn no_organization() -> ApiError {
    ApiError::forbidden("select an Organization context before accessing the Internal Control API")
}

fn not_entitled() -> ApiError {
    ApiError::forbidden("this Organization is not entitled to the Internal Control API")
}
