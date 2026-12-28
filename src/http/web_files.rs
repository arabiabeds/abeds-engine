//! The pages of `resources/web` and what they load: read from the disk for each request, so that nothing can be older
//! than the page that names it.
//!
//! A page is asked for each time, and the browser usually hears that it still has it. It names its stylesheets and
//! pictures with a hash of what is in them, and such an address may be kept for a year: another content has another
//! address. The modules are named without one, because a module that is loaded under two addresses is there twice.

use std::path::{Component, Path};

use laravel::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use laravel::http::middleware::CacheHeaders;
use laravel::http::{IntoMiddleware, layer};
use laravel::prelude::*;
use sha2::{Digest as _, Sha256};
use tokio::fs;
use tower_http::compression::CompressionLayer;
use tower_http::compression::predicate::{NotForContentType, Predicate, SizeAbove};

/// Kept, but the browser asks whether it is still the one.
const ASKED_AGAIN: &str = "no-cache";
const FOR_A_YEAR: &str = "public, max-age=31536000, immutable";

/// This one is made of others, in this order.
const TOKENS: &str = "brand/tokens.css";
const TOKEN_FILES: [&str; 5] = [
    "tokens-colors.css",
    "tokens-typography.css",
    "tokens-spacing.css",
    "tokens-fonts.css",
    "tokens-base.css",
];

/// What only the scripts of a page ask for. They read the hashes from a tag that every page of the portal has empty.
const FOR_SCRIPTS: [&str; 3] = ["icons.svg", "leaflet.js", "leaflet.css"];
const NO_HASHES: &str = r#"<meta name="ab-asset-manifest" content="">"#;

/// What stands in front of every page and its files.
pub fn served() -> impl IntoMiddleware {
    (compressed(), CacheHeaders::new().etag())
}

/// Not for what is small or packed already. An event stream has to arrive event by event.
pub fn compressed() -> impl IntoMiddleware {
    let worth_it = SizeAbove::new(1024)
        .and(NotForContentType::SSE)
        .and(NotForContentType::const_new("image/png"))
        .and(NotForContentType::const_new("image/jpeg"))
        .and(NotForContentType::const_new("application/pdf"))
        .and(NotForContentType::const_new("application/zip"))
        .and(NotForContentType::const_new("application/vnd.openxmlformats"));
    layer(CompressionLayer::new().compress_when(worth_it))
}

/// The names of the files that the portal loads from the root of its address, such as its modules.
pub fn at_the_root(web: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(web).into_iter().flatten().flatten();
    let files = entries.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()));
    let names = files.filter_map(|entry| entry.file_name().into_string().ok());
    names.filter(|name| kind_of(name).is_some()).collect()
}

/// Answers with a file that a page loads. `version` is the hash its address was given, if any.
pub async fn asset(path: &str, version: Option<&str>) -> laravel::Result<Response> {
    let kind = kind_of(path).ok_or_else(|| laravel::abort(404))?;
    let body = read(path).await.ok_or_else(|| laravel::abort(404))?;
    // An address from before a deploy gets what is there now, and nobody may keep it under that name.
    let is_this_one = version.is_some_and(|version| version == hash(&body));
    let cache = if is_this_one { FOR_A_YEAR } else { ASKED_AGAIN };
    Ok(([(CONTENT_TYPE, kind), (CACHE_CONTROL, cache)], body).into_response())
}

/// Answers with a page.
pub async fn page(path: &str) -> laravel::Result<Response> {
    let page = read(path).await.and_then(|page| String::from_utf8(page).ok());
    let page = page.ok_or_else(|| laravel::Error::msg(format!("resources/web/{path} is missing")))?;
    let headers = [(CONTENT_TYPE, "text/html; charset=utf-8"), (CACHE_CONTROL, ASKED_AGAIN)];
    let page = with_hashes(with_versions(&page).await).await;
    Ok((headers, page).into_response())
}

/// Fills in the tag that the scripts read.
async fn with_hashes(page: String) -> String {
    if !page.contains(NO_HASHES) {
        return page;
    }
    let mut hashes = Vec::new();
    for path in FOR_SCRIPTS {
        if let Some(body) = read(path).await {
            hashes.push(format!("/{path}={}", hash(&body)));
        }
    }
    let filled = NO_HASHES.replace(r#"content="""#, &format!(r#"content="{}""#, hashes.join(" ")));
    page.replacen(NO_HASHES, &filled, 1)
}

/// Adds the hash to the address of every stylesheet and picture between quotes.
async fn with_versions(page: &str) -> String {
    let mut versioned = Vec::new();
    for text in page.split('"') {
        let asset = text
            .strip_prefix('/')
            .filter(|path| path.ends_with(".css") || path.ends_with(".svg"));
        let body = match asset {
            Some(path) => read(path).await,
            None => None,
        };
        versioned.push(match body {
            Some(body) => format!("{text}?v={}", hash(&body)),
            None => text.to_owned(),
        });
    }
    versioned.join("\"")
}

async fn read(path: &str) -> Option<Vec<u8>> {
    // The path can come from an address, and only what lies below the folder is anybody's business.
    let is_below = Path::new(path)
        .components()
        .all(|part| matches!(part, Component::Normal(_)));
    if !is_below {
        return None;
    }
    let folder = laravel::config().app.resource_path("web");
    if path != TOKENS {
        return fs::read(folder.join(path)).await.ok();
    }
    let mut tokens = Vec::new();
    for name in TOKEN_FILES {
        tokens.extend(format!("/* {name} */\n").into_bytes());
        tokens.extend(fs::read(folder.join("brand").join(name)).await.ok()?);
        tokens.push(b'\n');
    }
    Some(tokens)
}

/// A file of any other kind is not for a browser, and neither is a page: those have addresses of their own.
fn kind_of(path: &str) -> Option<&'static str> {
    let (_, ending) = path.rsplit_once('.')?;
    Some(match ending {
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "ttf" => "font/ttf",
        _ => return None,
    })
}

/// Names a content. It guards nothing, so a few letters are enough.
fn hash(body: &[u8]) -> String {
    hex::encode(&Sha256::digest(body)[..6])
}
