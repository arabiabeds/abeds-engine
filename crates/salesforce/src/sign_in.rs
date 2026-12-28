//! Signing in as an application: with a token we sign ourselves, or with a password.

use std::time::Duration;

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::rsa::KeyPair;
use aws_lc_rs::signature::RSA_PKCS1_SHA256;
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use jiff::{SignedDuration, Timestamp};
use laravel::http::client;
use laravel::{Error, Result};
use serde::Deserialize;
use serde_json::json;

use super::refused;

const PATIENCE: Duration = Duration::from_secs(15);
/// The longest Salesforce takes.
const LIFETIME: SignedDuration = SignedDuration::from_mins(3);
const VERSION: &str = "v64.0";
const LOGIN: &str = "https://login.salesforce.com";

/// Who we are there. It has no `Debug`, because it holds keys.
#[derive(Clone)]
pub struct Account {
    /// The address of our organization.
    pub address: String,
    /// Where we sign in, when it is not the usual address: `https://test.salesforce.com` for a sandbox.
    pub login: String,
    pub client_id: String,
    pub username: String,
    pub credentials: Credentials,
    /// Of the API, such as `v64.0`. Empty for the one this was written for.
    pub version: String,
}

#[derive(Clone)]
pub enum Credentials {
    /// An RSA key as PEM text, whose certificate Salesforce knows. Line ends may be written as `\n`, because a
    /// setting has only one line.
    Key(String),
    Password {
        client_secret: String,
        password: String,
    },
}

pub(crate) struct Session {
    pub address: String,
    pub token: String,
}

/// An account whose key was read.
pub(crate) struct SignIn {
    account: Account,
    key: Option<KeyPair>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct SignedIn {
    access_token: String,
    instance_url: String,
}

impl SignIn {
    pub fn new(mut account: Account) -> Result<Self> {
        for address in [&mut account.address, &mut account.login] {
            *address = address.trim().trim_end_matches('/').to_owned();
        }
        if account.login.is_empty() {
            LOGIN.clone_into(&mut account.login);
        }
        let version = account.version.trim().trim_start_matches(['v', 'V']);
        account.version = if version.is_empty() {
            VERSION.to_owned()
        } else {
            format!("v{version}")
        };
        let key = match &account.credentials {
            Credentials::Key(pem) => Some(read_key(pem)?),
            Credentials::Password { .. } => None,
        };
        Ok(Self { account, key })
    }

    /// The path of something in the API.
    pub fn data(&self, path: &str) -> String {
        format!("/services/data/{}{path}", self.account.version)
    }

    pub async fn sign_in(&self) -> Result<Session> {
        let Account {
            address,
            login,
            client_id,
            username,
            credentials,
            ..
        } = &self.account;
        let form = match (credentials, &self.key) {
            (
                Credentials::Password {
                    client_secret,
                    password,
                },
                _,
            ) => vec![
                ("grant_type", "password"),
                ("client_id", client_id),
                ("client_secret", client_secret),
                ("username", username),
                ("password", password),
            ]
            .into_iter()
            .map(|(name, value)| (name, value.to_owned()))
            .collect(),
            (Credentials::Key(_), Some(key)) => vec![
                ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer".to_owned()),
                ("assertion", self.token(key)?),
            ],
            (Credentials::Key(_), None) => unreachable!("the key is read before"),
        };
        let answer = client::post(format!("{login}/services/oauth2/token"))
            .form(form)
            .timeout(PATIENCE)
            .await;
        // Neither the password nor the token stands in an error: it is the address and what went wrong.
        let answer = answer.map_err(|error| Error::msg(format!("salesforce sign-in: {error}")))?;
        if !answer.successful() {
            return Err(refused(&answer));
        }
        let SignedIn {
            access_token,
            instance_url,
        } = answer.json()?;
        if access_token.is_empty() {
            return Err(Error::msg("salesforce sign-in: the answer has no token"));
        }
        let instance_url = instance_url.trim().trim_end_matches('/');
        let address = if instance_url.is_empty() { address } else { instance_url };
        Ok(Session {
            address: address.to_owned(),
            token: access_token,
        })
    }

    /// Says who we are, signed with our key (RFC 7523).
    fn token(&self, key: &KeyPair) -> Result<String> {
        let Account {
            login,
            client_id,
            username,
            ..
        } = &self.account;
        let head = json!({"alg": "RS256", "typ": "JWT"});
        let claims = json!({
            "iss": client_id,
            "sub": username,
            "aud": login,
            "exp": (Timestamp::now() + LIFETIME).as_second(),
        });
        let encoded = [head, claims].map(|part| URL_SAFE_NO_PAD.encode(part.to_string()));
        let text = encoded.join(".");
        let mut signature = vec![0; key.public_modulus_len()];
        key.sign(&RSA_PKCS1_SHA256, &SystemRandom::new(), text.as_bytes(), &mut signature)
            .map_err(|_| Error::msg("salesforce sign-in: the key cannot sign"))?;
        Ok(format!("{text}.{}", URL_SAFE_NO_PAD.encode(signature)))
    }
}

/// Reads both forms such a key comes in: `PRIVATE KEY` and the older `RSA PRIVATE KEY`.
fn read_key(pem: &str) -> Result<KeyPair> {
    let unreadable = || Error::msg("the key for Salesforce is not an RSA key in PEM");
    let pem = pem.trim().trim_matches(['"', '\'']).replace("\\n", "\n");
    let mut lines = pem.lines().map(str::trim).filter(|line| !line.is_empty());
    let head = lines.next().unwrap_or_default();
    let body: String = lines.take_while(|line| !line.starts_with("-----")).collect();
    let der = STANDARD.decode(body).map_err(|_| unreadable())?;
    let key = match head {
        "-----BEGIN PRIVATE KEY-----" => KeyPair::from_pkcs8(&der),
        "-----BEGIN RSA PRIVATE KEY-----" => KeyPair::from_der(&der),
        _ => return Err(unreadable()),
    };
    key.map_err(|_| unreadable())
}

#[cfg(test)]
mod tests {
    use aws_lc_rs::encoding::{AsDer, Pkcs8V1Der};
    use aws_lc_rs::rsa::KeySize;
    use aws_lc_rs::signature::{KeyPair as _, RSA_PKCS1_2048_8192_SHA256, UnparsedPublicKey};
    use serde_json::Value;

    use super::*;

    /// A new key in both forms. The older one is the newer one without its first 26 bytes, which say what it is.
    fn keys() -> [String; 2] {
        let key = KeyPair::generate(KeySize::Rsa2048).unwrap();
        let der = AsDer::<Pkcs8V1Der>::as_der(&key).unwrap();
        let pem = |name: &str, der: &[u8]| {
            let body = STANDARD.encode(der);
            let lines: Vec<_> = body
                .as_bytes()
                .chunks(64)
                .map(|line| str::from_utf8(line).unwrap())
                .collect();
            let body = lines.join("\n");
            format!("-----BEGIN {name}-----\n{body}\n-----END {name}-----\n")
        };
        let der = der.as_ref();
        [pem("PRIVATE KEY", der), pem("RSA PRIVATE KEY", &der[26..])]
    }

    fn sign_in(key: &str) -> SignIn {
        let account = Account {
            address: String::new(),
            login: "https://test.salesforce.com/".into(),
            client_id: "client".into(),
            username: "abeds@parity.example".into(),
            credentials: Credentials::Key(key.into()),
            version: "61.0".into(),
        };
        SignIn::new(account).unwrap()
    }

    #[test]
    fn a_token_says_who_we_are_for_three_minutes() {
        let [key, old_key] = keys();
        let in_one_line = format!("\"{}\"", key.replace('\n', "\\n"));
        for key in [&key, &old_key, &in_one_line] {
            let sign_in = sign_in(key);
            let token = sign_in.token(sign_in.key.as_ref().unwrap()).unwrap();
            let (text, signature) = token.rsplit_once('.').unwrap();
            let public = sign_in.key.as_ref().unwrap().public_key().as_ref().to_vec();
            UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, public)
                .verify(text.as_bytes(), &URL_SAFE_NO_PAD.decode(signature).unwrap())
                .unwrap();
            let claims = URL_SAFE_NO_PAD.decode(text.split_once('.').unwrap().1).unwrap();
            let claims: Value = serde_json::from_slice(&claims).unwrap();
            assert_eq!(claims["aud"], "https://test.salesforce.com");
            assert_eq!(
                (&claims["iss"], &claims["sub"]),
                (&json!("client"), &json!("abeds@parity.example"))
            );
            let left = claims["exp"].as_i64().unwrap() - Timestamp::now().as_second();
            assert!((178..=180).contains(&left), "{left}");
        }
    }

    #[test]
    fn the_version_has_a_v() {
        assert_eq!(sign_in(&keys()[0]).data("/query"), "/services/data/v61.0/query");
    }

    #[test]
    fn a_text_that_is_no_key_is_refused() {
        for text in [
            "",
            "secret",
            "-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----",
        ] {
            assert!(read_key(text).is_err(), "{text}");
        }
    }
}
