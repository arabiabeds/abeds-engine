//! Password hashes shared with the Go service: `pbkdf2-sha256$<iterations>$<salt>$<derived key>`,
//! both in unpadded base64.
//!
//! The number of iterations is stored with each hash, so raising `ITERATIONS` changes new hashes
//! and every old one still verifies at its own cost.

use abeds_db::PasswordHash;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD_NO_PAD;
use pbkdf2::pbkdf2_hmac;
use sha2::Sha256;
use subtle::ConstantTimeEq as _;

const PREFIX: &str = "pbkdf2-sha256";
/// OWASP's minimum for PBKDF2 with HMAC-SHA-256, and the Go service's number.
const ITERATIONS: u32 = 210_000;

/// Checked when there is no account, so that an unknown name takes as long as a wrong password. Its
/// iterations must be the ones real hashes have.
const NOBODY: &str = "pbkdf2-sha256$210000$AAAAAAAAAAAAAAAAAAAAAA$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

/// Takes tens of milliseconds of processor time: outside a blocking task, call [`make`].
#[must_use]
pub fn hash(password: &str) -> PasswordHash {
    let salt: [u8; 16] = rand::random();
    let mut derived = [0; 32];
    pbkdf2_hmac::<Sha256>(password.as_bytes(), &salt, ITERATIONS, &mut derived);
    format!(
        "{PREFIX}${ITERATIONS}${}${}",
        STANDARD_NO_PAD.encode(salt),
        STANDARD_NO_PAD.encode(derived)
    )
    .into()
}

/// [`hash`], off the request's thread.
pub async fn make(password: &str) -> laravel::Result<PasswordHash> {
    let password = password.to_owned();
    Ok(laravel::task::spawn_blocking(move || hash(&password)).await?)
}

/// Checks a password against the account's hash, off the request's thread.
///
/// Call it for an unknown account too, with `None`: skipping the work would tell the caller which
/// names exist.
pub async fn verify(stored: Option<PasswordHash>, password: &str) -> laravel::Result<bool> {
    let password = password.to_owned();
    let matches = laravel::task::spawn_blocking(move || {
        let matches = is_match(stored.as_ref().map_or(NOBODY, PasswordHash::expose), &password);
        // Whatever matched `NOBODY`, there is no account to sign in to.
        matches && stored.is_some()
    })
    .await?;
    Ok(matches)
}

/// Whether `stored` is a hash of `password`, whatever its cost was when it was made. A text that is
/// no such hash matches nothing.
#[must_use]
pub fn is_match(stored: &str, password: &str) -> bool {
    let Some((iterations, salt, expected)) = parse(stored) else {
        return false;
    };
    let mut derived = vec![0; expected.len()];
    pbkdf2_hmac::<Sha256>(password.as_bytes(), &salt, iterations, &mut derived);
    derived.ct_eq(&expected).into()
}

/// The iterations, the salt and the derived key. An empty derived key is refused, because comparing
/// zero bytes would accept every password.
fn parse(stored: &str) -> Option<(u32, Vec<u8>, Vec<u8>)> {
    let [PREFIX, iterations, salt, derived] = stored.split('$').collect::<Vec<_>>()[..] else {
        return None;
    };
    let iterations = iterations.parse().ok().filter(|iterations| *iterations > 0)?;
    let salt = STANDARD_NO_PAD.decode(salt).ok()?;
    let derived = STANDARD_NO_PAD
        .decode(derived)
        .ok()
        .filter(|derived| !derived.is_empty())?;
    Some((iterations, salt, derived))
}
