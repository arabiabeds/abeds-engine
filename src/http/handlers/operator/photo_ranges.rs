//! The addresses that may load the photos partners get from us. A change works at once here, and within 30 seconds in the
//! Go service.

use std::net::IpAddr;

use abeds_auth::internal::Operator;
use abeds_db::image_cdn::{self, AllowedRange};
use abeds_foundation::error::ApiError;
use axum::Extension;
use ipnet::IpNet;
use laravel::config::Section;
use laravel::db;
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use crate::config::partner_api::Images;
use crate::http::answers::{answer, id, ok, refused};
use crate::http::operator::read;
use crate::services::photos::{OwnPhotos, reload_visitors};

const LONGEST_LABEL: usize = 200;

#[derive(Serialize)]
struct Ranges {
    mode: String,
    total: usize,
    entries: Vec<AllowedRange>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Form {
    /// One address, or a range of them.
    cidr: String,
    label: String,
    client_id: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Change {
    enabled: Option<bool>,
}

#[derive(Serialize)]
struct Deleted {
    deleted: bool,
    id: i64,
}

pub async fn index(images: Section<Images>) -> laravel::Result<Response> {
    let entries = image_cdn::allowed().await?;
    ok(&Ranges {
        mode: images.mode(),
        total: entries.len(),
        entries,
    })
}

pub async fn store(
    Extension(operator): Extension<Operator>,
    photos: Inject<OwnPhotos>,
    request: Request,
) -> laravel::Result<Response> {
    let form: Form = read(&request)?;
    let range = range(&form.cidr).ok_or_else(|| {
        let message = "cidr must be an IP address or a CIDR range, e.g. 203.0.113.7 or 203.0.113.0/24";
        invalid("cidr", message)
    })?;
    let label = form.label.trim();
    if label.is_empty() || label.chars().count() > LONGEST_LABEL {
        let message = "label is required (who this address belongs to), at most 200 characters";
        return Err(invalid("label", message));
    }
    let added = image_cdn::allow(&range, label, form.client_id.trim(), &operator.name).await;
    let added = added.map_err(|error| {
        if db::is_unique_violation(&error) {
            return refused(ApiError::conflict(format!("{range} is already on the allowlist")));
        }
        error
    })?;
    make_known(photos).await;
    answer(StatusCode::CREATED, &added)
}

pub async fn update(
    Params(range): Params<String>,
    photos: Inject<OwnPhotos>,
    request: Request,
) -> laravel::Result<Response> {
    let id = id("id", &range)?;
    let Change { enabled } = read(&request)?;
    let is_enabled = enabled.ok_or_else(|| invalid("enabled", "enabled (true or false) is required"))?;
    let changed = image_cdn::set_enabled(id, is_enabled).await?;
    let changed = changed.ok_or_else(no_such_range)?;
    make_known(photos).await;
    ok(&changed)
}

pub async fn destroy(Params(range): Params<String>, photos: Inject<OwnPhotos>) -> laravel::Result<Response> {
    let id = id("id", &range)?;
    if !image_cdn::forget(id).await? {
        return Err(no_such_range());
    }
    make_known(photos).await;
    ok(&Deleted { deleted: true, id })
}

/// Lets a change work at once. When this fails, the list is read again within half a minute anyway.
async fn make_known(photos: Inject<OwnPhotos>) {
    let _ = reload_visitors(photos).await;
}

/// The range as the table keeps it, which takes no bits behind the length: `203.0.113.7/24` is `203.0.113.0/24`.
fn range(text: &str) -> Option<String> {
    let text = text.trim();
    let range = match text.parse::<IpNet>() {
        Ok(range) => range.trunc(),
        Err(_) => IpNet::from(text.parse::<IpAddr>().ok()?.to_canonical()),
    };
    Some(range.to_string())
}

fn no_such_range() -> laravel::Error {
    refused(ApiError::not_found("no such allowlist entry"))
}

fn invalid(field: &str, message: &str) -> laravel::Error {
    refused(ApiError::invalid(message).with_field(field))
}

#[cfg(test)]
mod tests {
    use super::range;

    #[test]
    fn a_range_is_written_as_the_table_keeps_it() {
        assert_eq!(range(" 203.0.113.7 ").as_deref(), Some("203.0.113.7/32"));
        assert_eq!(range("203.0.113.7/24").as_deref(), Some("203.0.113.0/24"));
        assert_eq!(range("2001:DB8::1/32").as_deref(), Some("2001:db8::/32"));
        assert_eq!(range("::ffff:203.0.113.7").as_deref(), Some("203.0.113.7/32"));
        assert_eq!(range("203.0.113.0/33"), None);
        assert_eq!(range("photos.example"), None);
    }
}
