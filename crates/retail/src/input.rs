//! What people type into the forms of the retail site, checked the same way wherever it is asked for.

use std::ops::RangeInclusive;

use abeds_auth::password;
use abeds_auth::retail::{LANGUAGES, Role};
use abeds_db::{Error, PasswordHash, Result};
use abeds_foundation::error::ApiError;

use crate::refused;

// Counted in bytes, like every length here but that of `written`: the Go service does, and both must take the same
// texts.
const MAX_NAME: usize = 200;
const MAX_EMAIL: usize = 254;

pub(crate) fn invalid(field: &str, message: impl Into<String>) -> Error {
    refused(ApiError::invalid(message).with_field(field))
}

/// The name of an agency or a person, without the spaces around it.
pub(crate) fn name(field: &str, name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.len() > MAX_NAME {
        let message = format!("{field} is required (at most {MAX_NAME} characters)");
        return Err(invalid(field, message));
    }
    Ok(name.to_owned())
}

/// What somebody wrote, without the spaces around it. `letters` says how long it may be, and `message` says so to them.
pub(crate) fn written(field: &str, text: &str, letters: RangeInclusive<usize>, message: &str) -> Result<String> {
    let text = text.trim();
    if letters.contains(&text.chars().count()) {
        return Ok(text.to_owned());
    }
    Err(invalid(field, message))
}

pub(crate) fn language(field: &str, language: String) -> Result<String> {
    if LANGUAGES.contains(&&*language) {
        return Ok(language);
    }
    Err(invalid(field, format!("{field} must be en or tr")))
}

/// Three letters, whatever their case. A Turkish keyboard types `ı` for a small `I`, and that is taken for one.
pub(crate) fn currency(field: &str, code: &str) -> Result<String> {
    let code = code.trim().to_uppercase();
    if is_code(&code, 3) {
        return Ok(code);
    }
    Err(invalid(field, format!("{field} must be a 3-letter ISO code")))
}

/// Two letters, or nothing for an agency that sells where the one above it does. Only ASCII letters, small or not:
/// `ı` is no spelling of a country.
pub(crate) fn country(code: &str) -> Result<Option<String>> {
    let code = code.trim().to_ascii_uppercase();
    if code.is_empty() {
        return Ok(None);
    }
    if is_code(&code, 2) {
        return Ok(Some(code));
    }
    let message = "country_code must be an ISO 3166-1 alpha-2 country code, e.g. AE";
    Err(invalid("country_code", message))
}

/// Two letters, or nothing when nobody asked the guest. Like a currency it takes `ı` for `I`.
pub(crate) fn nationality(code: &str) -> Result<String> {
    let code = code.trim().to_uppercase();
    if code.is_empty() || is_code(&code, 2) {
        return Ok(code);
    }
    let message = "nationality must be a 2-letter ISO country code";
    Err(invalid("nationality", message))
}

fn is_code(code: &str, length: usize) -> bool {
    code.len() == length && code.bytes().all(|byte| byte.is_ascii_uppercase())
}

pub(crate) fn commission(percent: f64) -> Result<f64> {
    if (0.0..=100.0).contains(&percent) {
        return Ok(percent);
    }
    let message = "commission_percent must be between 0 and 100";
    Err(invalid("commission_percent", message))
}

pub(crate) fn credit_limit(limit: f64) -> Result<f64> {
    if limit >= 0.0 {
        return Ok(limit);
    }
    Err(invalid("credit_limit", "credit_limit cannot be negative"))
}

pub(crate) fn role(name: String) -> Result<String> {
    if Role::parse(&name).is_some() {
        return Ok(name);
    }
    let roles = Role::ALL.map(Role::as_str).join(", ");
    Err(invalid("role", format!("role must be one of {roles}")))
}

pub(crate) async fn password(password: &str) -> Result<PasswordHash> {
    if !(10..=128).contains(&password.len()) {
        return Err(invalid("password", "the password must be 10 to 128 characters long"));
    }
    password::make(password).await
}

/// An address alone, without a name or anything else mail allows around one.
pub(crate) fn email(field: &str, address: &str) -> Result<String> {
    let address = address.trim();
    if address.len() > MAX_EMAIL {
        return Err(invalid(field, format!("{field} is too long")));
    }
    let is_address = address
        .split_once('@')
        .is_some_and(|(user, domain)| is_dot_atom(user) && is_dot_atom(domain));
    if is_address {
        return Ok(address.to_owned());
    }
    Err(invalid(field, format!("{field} must be a plain e-mail address")))
}

/// An address that may be missing.
pub(crate) fn optional_email(field: &str, address: &str) -> Result<String> {
    if address.trim().is_empty() {
        return Ok(String::new());
    }
    email(field, address)
}

/// Words with a dot between them: `dot-atom` of RFC 5322, with every letter beyond ASCII.
fn is_dot_atom(text: &str) -> bool {
    let is_allowed =
        |letter: char| !letter.is_ascii() || (letter.is_ascii_graphic() && !r#"()<>[]:;@\,""#.contains(letter));
    text.split('.')
        .all(|word| !word.is_empty() && word.chars().all(is_allowed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_stands_alone() {
        for address in ["a@b", " a@b ", "first.last+tag@mail.example.com", "ü@örnek.example"] {
            assert!(email("email", address).is_ok(), "{address}");
        }
        for address in [
            "",
            "a",
            "a@",
            "@b",
            "a@b@c",
            "a b@c",
            ".a@b",
            "a..b@c",
            "a@b.",
            "A <a@b>",
            "\"a b\"@c",
            "a@b (home)",
        ] {
            assert!(email("email", address).is_err(), "{address}");
        }
    }

    #[test]
    fn a_code_is_written_in_capitals() {
        assert_eq!(currency("currency", " eur ").unwrap(), "EUR");
        assert_eq!(currency("currency", "ınr").unwrap(), "INR");
        assert!(currency("currency", "eu").is_err());
        assert_eq!(country("tr").unwrap().as_deref(), Some("TR"));
        assert_eq!(country(" ").unwrap(), None);
        assert!(country("ı").is_err());
    }
}
