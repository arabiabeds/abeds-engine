//! The keys of the signed-in account for the partner API, with their secrets.

use abeds_auth::accounts::Accounts;
use abeds_auth::portal::PortalPrincipal;
use abeds_foundation::json::whole_seconds;
use axum::Extension;
use jiff::Timestamp;
use laravel::config::Section;
use laravel::prelude::*;
use serde::Serialize;

use crate::config::partner_api::Images;
use crate::http::answers::ok;

#[derive(Serialize)]
struct Keys {
    keys: Vec<Key>,
    /// Where they are used, for the first call that the page writes. It takes its own address when this is empty.
    base_url: String,
}

#[derive(Serialize)]
struct Key {
    name: String,
    api_key: String,
    api_secret: String,
    mode: String,
    status: &'static str,
    #[serde(serialize_with = "whole_seconds")]
    created_at: Timestamp,
}

pub async fn index(
    accounts: Inject<Accounts>,
    addresses: Section<Images>,
    Extension(user): Extension<PortalPrincipal>,
) -> laravel::Result<Response> {
    let keys = accounts.keys(&user).await?.into_iter().map(|key| Key {
        name: key.name,
        api_key: key.api_key,
        api_secret: key.secret.expose().to_owned(),
        mode: key.mode,
        status: "active",
        created_at: key.created_at,
    });
    ok(&Keys {
        keys: keys.collect(),
        base_url: addresses.public_url.trim().to_owned(),
    })
}
