//! The keys of the partner API.

use abeds_auth::Secret;
use abeds_auth::client::Module;
use abeds_auth::internal::Operator;
use abeds_retail::{KeyView, RetailService};
use axum::Extension;
use laravel::prelude::*;
use serde::Serialize;

use crate::http::answers::{answer, ok};
use crate::http::operator::read;

#[derive(Serialize)]
struct Keys {
    total: usize,
    partner_keys: Vec<KeyView>,
    /// What a key can be limited to.
    modules: [Module; 7],
}

/// A key with its secret, which is in no other answer.
#[derive(Serialize)]
struct KeyWithSecret<'a> {
    api_secret: &'a str,
    partner_key: KeyView,
}

pub async fn index(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
) -> laravel::Result<Response> {
    let partner_keys = service.desk(&operator).partner_keys().await?;
    ok(&Keys {
        total: partner_keys.len(),
        partner_keys,
        modules: Module::ALL,
    })
}

pub async fn store(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    request: Request,
) -> laravel::Result<Response> {
    let made = service.desk(&operator).create_partner_key(&read(&request)?).await?;
    with_secret(StatusCode::CREATED, made)
}

pub async fn update(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Params(api_key): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let form = read(&request)?;
    ok(&service.desk(&operator).update_partner_key(&api_key, &form).await?)
}

pub(super) fn with_secret(status: StatusCode, (partner_key, secret): (KeyView, Secret)) -> laravel::Result<Response> {
    let api_secret = secret.expose();
    answer(
        status,
        &KeyWithSecret {
            partner_key,
            api_secret,
        },
    )
}
