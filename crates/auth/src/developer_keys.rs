//! The partner keys of developers.
//!
//! A developer of a partner tries the API with a key for the test mode, which never books anything. An account has one
//! active key of each mode.

use abeds_db::api_credentials::{self, NewCredential};
use abeds_foundation::seal::Sealer;
use jiff::Timestamp;

use crate::client::new_pair;
use crate::{Mode, Secret};

/// An active key as the account that owns it sees it.
#[derive(Debug)]
pub struct DeveloperKey {
    pub name: String,
    pub api_key: String,
    pub secret: Secret,
    pub mode: String,
    pub created_at: Timestamp,
}

/// The active keys of an account, the newest first.
pub(crate) async fn of_account(sealer: &Sealer, account_id: i64) -> laravel::Result<Vec<DeveloperKey>> {
    let mut keys = Vec::new();
    for key in api_credentials::of_account(account_id).await? {
        let secret = sealer.open_parts(&key.secret_nonce, &key.secret_ciphertext)?;
        keys.push(DeveloperKey {
            name: key.name,
            api_key: key.api_key,
            secret: Secret::new(String::from_utf8(secret)?),
            mode: key.mode,
            created_at: key.created_at,
        });
    }
    Ok(keys)
}

/// Gives an account a key for the test mode, unless it has one. The answer says whether it got one.
pub(crate) async fn issue_test_key(
    sealer: &Sealer,
    account_id: i64,
    organization_id: i64,
    name: &str,
    by: &str,
) -> laravel::Result<bool> {
    let (api_key, secret) = new_pair(Mode::Test);
    let (secret_nonce, secret_ciphertext) = sealer.seal_parts(secret.expose().as_bytes());
    let new = NewCredential {
        organization_id,
        portal_user_id: account_id,
        name,
        api_key,
        mode: Mode::Test.as_str(),
        secret_ciphertext,
        secret_nonce,
    };
    api_credentials::create_missing(new, by).await
}
