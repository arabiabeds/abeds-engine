//! Our own address for a supplier's image.
//!
//! A partner can get `{base}/cdn/v1/images/{signature}/{source}{.ext}` instead of the supplier's
//! address, with the source in base64url. The signature keeps that endpoint from fetching whatever
//! somebody writes into a link. Both services sign alike, so either can serve what the other named.

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use hmac::{Hmac, KeyInit as _, Mac as _};
use sha2::Sha256;

use crate::seal::SealError;

const PATH: &str = "/cdn/v1/images/";
/// 128 bits, which keeps the link short and still cannot be guessed.
const SIGNATURE_LEN: usize = 16;
const MAX_SOURCE_LEN: usize = 2048;
/// Some clients tell the type of an image by its name.
const EXTENSIONS: [&str; 6] = ["jpg", "jpeg", "png", "webp", "gif", "avif"];

/// Turns the addresses of images into ours. It has no `Debug`, because it holds the key.
pub struct ImageLinks {
    key: Vec<u8>,
    /// Everything before the signature.
    start: String,
}

impl ImageLinks {
    /// `base` is the scheme and host our links start with.
    #[must_use]
    pub fn new(key: &[u8], base: &str) -> Self {
        Self {
            key: key.to_vec(),
            start: format!("{}{PATH}", base.trim_end_matches('/')),
        }
    }

    /// Derives the key from the shared one (`SUPPLIER_CREDENTIALS_KEY`), so that a deployment needs
    /// no secret of its own for this.
    pub fn with_shared_key(base64_key: &str, base: &str) -> Result<Self, SealError> {
        let shared = STANDARD.decode(base64_key.trim()).map_err(|_| SealError::Key)?;
        let key = mac(&shared, "abeds image cdn v1").finalize().into_bytes();
        Ok(Self::new(&key, base))
    }

    /// Our link to the image at `source`. Whatever is no web address, or ours already, stays as it is.
    #[must_use]
    pub fn link(&self, source: &str) -> String {
        let source = source.trim();
        if source.len() > MAX_SOURCE_LEN || source.starts_with(&self.start) {
            return source.to_owned();
        }
        let Some(path) = web_path(source) else {
            return source.to_owned();
        };
        let signature = mac(&self.key, source).finalize().into_bytes();
        let signature = URL_SAFE_NO_PAD.encode(&signature[..SIGNATURE_LEN]);
        let mut link = format!("{}{signature}/{}", self.start, URL_SAFE_NO_PAD.encode(source));
        if let Some(extension) = extension(path) {
            link.push('.');
            link.push_str(extension);
        }
        link
    }

    /// The address of the image that a link of ours names by its last two parts. `None` for a link that nobody with our
    /// key has made.
    #[must_use]
    pub fn open(&self, signature: &str, name: &str) -> Option<String> {
        // No encoded source has a dot in it, so the first one begins the extension.
        let source = name.split('.').next()?;
        let source = String::from_utf8(URL_SAFE_NO_PAD.decode(source).ok()?).ok()?;
        let signature = URL_SAFE_NO_PAD.decode(signature).ok()?;
        let is_ours =
            signature.len() == SIGNATURE_LEN && mac(&self.key, &source).verify_truncated_left(&signature).is_ok();
        (is_ours && (1..=MAX_SOURCE_LEN).contains(&source.len())).then_some(source)
    }
}

fn mac(key: &[u8], text: &str) -> Hmac<Sha256> {
    let mut mac = Hmac::new_from_slice(key).expect("HMAC takes a key of any length");
    mac.update(text.as_bytes());
    mac
}

/// The path of an absolute `http` or `https` address, without its query. `None` for anything else.
fn web_path(address: &str) -> Option<&str> {
    let (scheme, rest) = address.split_once("://")?;
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")) {
        return None;
    }
    let rest = rest.split(['?', '#']).next()?;
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let is_broken = |text: &str| text.contains(|c: char| c.is_ascii_control());
    (!host.is_empty() && !host.contains([' ', '%']) && !is_broken(address)).then_some(path)
}

fn extension(path: &str) -> Option<&'static str> {
    let name = path.rsplit('/').next()?;
    let (_, found) = name.rsplit_once('.')?;
    EXTENSIONS.into_iter().find(|known| found.eq_ignore_ascii_case(known))
}
