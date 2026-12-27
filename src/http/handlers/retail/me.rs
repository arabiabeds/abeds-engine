//! The signed-in user.

use abeds_auth::retail::{LANGUAGES, Permission, RetailPrincipal, Role};
use abeds_retail::{ApiAvailability, RetailService};
use jiff::Timestamp;
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use crate::http::retail::{Agent, ok, read};

/// Who is signed in and what they may do, with every role there is, so that the pages can offer them. What the pages
/// hide, the server refuses all the same.
#[derive(Serialize)]
struct Me<'a> {
    user: User<'a>,
    agency: Agency<'a>,
    permissions: &'a [Permission],
    roles: [RoleOffer; Role::ALL.len()],
    languages: [&'static str; LANGUAGES.len()],
    #[serde(skip_serializing_if = "Option::is_none")]
    api_bookings: Option<ApiAvailability>,
}

#[derive(Serialize)]
struct User<'a> {
    id: i64,
    email: &'a str,
    full_name: &'a str,
    role: Role,
    language: &'a str,
    /// Their own choice, if they made one.
    language_override: Option<&'a str>,
    last_login_at: Option<Timestamp>,
}

#[derive(Serialize)]
struct Agency<'a> {
    id: i64,
    name: &'a str,
    is_root: bool,
    default_language: &'a str,
    default_currency: &'a str,
    country_code: String,
}

#[derive(Serialize)]
struct RoleOffer {
    role: Role,
    permissions: &'static [Permission],
}

pub async fn show(service: Inject<RetailService>, who: Authenticated<Agent>) -> laravel::Result<Response> {
    view(&service, &who).await
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Change {
    full_name: Option<String>,
    language: Option<String>,
}

pub async fn update(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    request: Request,
) -> laravel::Result<Response> {
    let Change { full_name, language } = read(&request)?;
    let user = service.update_me(&who, full_name, language).await?;
    view(&service, &RetailPrincipal { user, role: who.role }).await
}

async fn view(service: &RetailService, who: &RetailPrincipal) -> laravel::Result<Response> {
    let user = &who.user;
    ok(&Me {
        user: User {
            id: user.id,
            email: &user.email,
            full_name: &user.full_name,
            role: who.role,
            language: who.language(),
            language_override: user.language.as_deref(),
            last_login_at: user.last_login_at,
        },
        agency: Agency {
            id: user.agency_id,
            name: &user.agency_name,
            is_root: user.agency_parent_id.is_none(),
            default_language: &user.agency_language,
            default_currency: &user.agency_currency,
            country_code: service.country(who).await,
        },
        permissions: who.role.permissions(),
        roles: Role::ALL.map(|role| RoleOffer {
            role,
            permissions: role.permissions(),
        }),
        languages: LANGUAGES,
        api_bookings: service.api_availability(who).await,
    })
}
