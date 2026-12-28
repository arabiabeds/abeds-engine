//! The photos of hotels at our own address: which names partners get for them, and what stands behind those names. See
//! `abeds_photos`.
//!
//! `IMAGE_CDN_MODE` says how much of it there is:
//!
//! ```text
//! off       nothing: partners get the addresses of the suppliers
//! serve     our addresses work for whoever is on the list, but no answer names them yet
//! rewrite   partners get our addresses
//! ```

use std::sync::Arc;

use abeds_foundation::image_links::ImageLinks;
use abeds_partner_api::search::PartnerImages;
use abeds_photos::Photos;
use abeds_webhooks::Network;
use laravel::config::Section;
use laravel::container::singleton;
use laravel::prelude::*;

use crate::config::partner_api::Images;

/// What serves the photos, or `None` when that is switched off.
pub struct OwnPhotos(pub Option<Arc<Photos>>);

#[singleton]
async fn own_photos(config: Section<Images>) -> laravel::Result<OwnPhotos> {
    if !is_served(&config)? {
        return Ok(OwnPhotos(None));
    }
    let folder = laravel::config().app.base_path.join(&config.folder);
    let photos = Photos::new(links(&config)?, folder, config.megabytes << 20, Network::public())?;
    Ok(OwnPhotos(Some(Arc::new(photos))))
}

/// A word that is none of the three is an error: somebody wanted to switch something on.
fn is_served(config: &Images) -> laravel::Result<bool> {
    match &*config.mode() {
        "" | "off" => Ok(false),
        "serve" | "rewrite" => Ok(true),
        mode => Err(wrong(format!(
            "IMAGE_CDN_MODE must be off, serve or rewrite, got {mode:?}"
        ))),
    }
}

/// How the answers to partners name a photo.
pub fn for_partners(config: &Images) -> laravel::Result<PartnerImages> {
    if config.mode() != "rewrite" {
        return Ok(PartnerImages::default());
    }
    if !config.base().to_ascii_lowercase().starts_with("http") {
        return Err(wrong(
            "IMAGE_CDN_MODE=rewrite needs IMAGE_CDN_BASE_URL or PUBLIC_BASE_URL",
        ));
    }
    Ok(PartnerImages(Some(Arc::new(links(config)?))))
}

/// The Go service signs with the same key, so each of the two opens what the other has named.
fn links(config: &Images) -> laravel::Result<ImageLinks> {
    match (config.signing_key.trim(), &config.credentials_key) {
        ("", Some(shared)) => Ok(ImageLinks::with_shared_key(shared, config.base())?),
        ("", None) => Err(wrong("our addresses of photos need IMAGE_CDN_SIGNING_KEY")),
        (key, _) => Ok(ImageLinks::new(key.as_bytes(), config.base())),
    }
}

fn wrong(setting: impl Into<String>) -> laravel::Error {
    laravel::Error::msg(setting)
}

/// Reads again who may load the photos: the list can be changed in the Go service too.
pub async fn reload_visitors(photos: Inject<OwnPhotos>) -> laravel::Result<()> {
    match &photos.0 {
        Some(photos) => photos.reload_visitors().await,
        None => Ok(()),
    }
}

/// Writes down how much was loaded, also when the server stops.
pub async fn write_counters(photos: Inject<OwnPhotos>) -> laravel::Result<()> {
    match &photos.0 {
        Some(photos) => photos.write_counters().await,
        None => Ok(()),
    }
}

/// Makes room for new photos.
pub async fn tidy(photos: Inject<OwnPhotos>) -> laravel::Result<()> {
    if let Some(photos) = &photos.0 {
        let tidied = photos.tidy().await?;
        if tidied.deleted > 0 {
            tracing::info!(?tidied, "photos that nobody has loaded for long are deleted");
        }
    }
    Ok(())
}
