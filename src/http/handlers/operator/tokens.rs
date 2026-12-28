//! The tokens of programs that call the Internal Control API. The text of a token is in the answer that makes it and
//! nowhere else: we keep only its digest.

use abeds_auth::internal::{Operator, mint};
use abeds_db::internal_tokens::{self, InternalToken};
use abeds_foundation::error::ApiError;
use abeds_foundation::json::parse_rfc3339;
use axum::Extension;
use jiff::{Timestamp, ToSpan as _};
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use crate::http::answers::{answer, id, ok, refused};
use crate::http::operator::read;

const LONGEST_NAME: usize = 200;

#[derive(Serialize)]
struct Tokens {
    total: usize,
    tokens: Vec<InternalToken>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Form {
    display_name: String,
    scopes: Vec<String>,
    /// Wins over the number of days. A token without either works until somebody revokes it.
    expires_at: Option<String>,
    expires_in_days: Option<i64>,
}

/// The pages of the portal read these names.
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Minted<'a> {
    token: &'a str,
    #[serde(rename = "TokenID")]
    id: i64,
    #[serde(rename = "OrganizationID")]
    organization_id: i64,
    display_name: String,
    scopes: Vec<String>,
    expires_at: Option<Timestamp>,
    created_at: Timestamp,
}

#[derive(Serialize)]
struct Deleted {
    deleted: bool,
    token_id: i64,
}

pub async fn index(Extension(operator): Extension<Operator>) -> laravel::Result<Response> {
    let tokens = internal_tokens::of_organization(operator.organization_id).await?;
    ok(&Tokens {
        total: tokens.len(),
        tokens,
    })
}

/// Makes a token that can do no more than whoever asks for it: else managing tokens alone would open everything.
pub async fn store(Extension(operator): Extension<Operator>, request: Request) -> laravel::Result<Response> {
    let form: Form = read(&request)?;
    let name = form.display_name.trim();
    if name.is_empty() {
        return Err(invalid("display_name", "display_name is required"));
    }
    if name.chars().count() > LONGEST_NAME {
        return Err(invalid("display_name", "display_name is at most 200 characters"));
    }
    let expires_at = form.expires_at()?;
    let scopes = form.scopes.iter().map(|scope| scope.trim());
    if let Some(scope) = scopes.into_iter().find(|scope| !operator.may_grant(scope)) {
        let message = match operator.is_program() {
            true => format!("a token cannot grant scope {scope}, which it does not hold itself"),
            false => format!("this account cannot grant scope {scope}"),
        };
        return Err(refused(ApiError::forbidden(message)));
    }

    let (secret, token) = mint(operator.organization_id, name, &form.scopes, expires_at).await?;
    let minted = Minted {
        token: secret.expose(),
        id: token.id,
        organization_id: token.organization_id,
        display_name: token.display_name,
        scopes: token.scopes,
        expires_at: token.expires_at,
        created_at: token.created_at,
    };
    answer(StatusCode::CREATED, &minted)
}

/// Revokes a token. It stays in the list, and revoking it again is no mistake.
pub async fn destroy(
    Extension(operator): Extension<Operator>,
    Params(token): Params<String>,
) -> laravel::Result<Response> {
    let token_id = id("token_id", &token)?;
    if !internal_tokens::revoke(operator.organization_id, token_id).await? {
        return Err(refused(ApiError::not_found("no such token")));
    }
    ok(&Deleted {
        deleted: true,
        token_id,
    })
}

impl Form {
    fn expires_at(&self) -> laravel::Result<Option<Timestamp>> {
        let now = Timestamp::now();
        let (field, end) = match (&self.expires_at, self.expires_in_days) {
            (Some(text), _) => ("expires_at", parse_rfc3339(text)),
            (None, Some(days @ 1..)) => {
                let hours = days.checked_mul(24).and_then(|hours| 0.hours().try_hours(hours).ok());
                ("expires_in_days", hours.and_then(|hours| now.checked_add(hours).ok()))
            }
            _ => return Ok(None),
        };
        match end {
            Some(end) if end > now => Ok(Some(end)),
            Some(_) => Err(invalid(field, "the token must expire in the future")),
            None => Err(invalid(field, "this is no moment a token can expire at")),
        }
    }
}

fn invalid(field: &str, message: &str) -> laravel::Error {
    refused(ApiError::invalid(message).with_field(field))
}
