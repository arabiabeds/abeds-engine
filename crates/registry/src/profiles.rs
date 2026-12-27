//! How a supplier is reached: over which protocol, at which address, with which settings and credentials.

use std::collections::BTreeMap;

use abeds_auth::internal::Operator;
use abeds_db::supplier_profiles::{self, Credentials, Profile, ProfileChange, SealedProfile};
use abeds_db::{Error, Result, suppliers};
use serde::Deserialize;
use serde_json::Value;
use serde_json::value::RawValue;

use crate::{Registry, Secret, invalid, no_such, refused, require_organization};
use abeds_foundation::error::ApiError;

/// The most rates of a room that Expedia answers with.
const MOST_RATE_PLANS: u64 = 250;

/// A profile as it is filled in. The settings are replaced as a whole; credentials that are not named stay.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ProfileForm {
    /// Missing for an enabled one.
    pub enabled: Option<bool>,
    pub endpoint: Option<String>,
    pub configuration: Option<Box<RawValue>>,
    pub secret: Option<Value>,
    pub remove_secret: bool,
    /// Missing for the first key there was.
    pub secret_key_version: i32,
}

impl Registry {
    pub async fn profiles(&self, operator: &Operator, supplier_id: i64) -> Result<Vec<Profile>> {
        crate::suppliers::find(operator, supplier_id).await?;
        supplier_profiles::of_supplier(supplier_id).await
    }

    /// Makes or changes the profile of a supplier over an adapter.
    ///
    /// The service that holds the connections builds every enabled profile of an active supplier, and one it cannot build
    /// stops the others from being read again. So such a profile needs credentials here already.
    pub async fn save_profile(
        &self,
        operator: &Operator,
        supplier_id: i64,
        adapter_id: i64,
        form: ProfileForm,
    ) -> Result<Profile> {
        let missing = || no_such("supplier or adapter");
        let supplier = suppliers::find(operator.organization_id, supplier_id).await?;
        let supplier = supplier.ok_or_else(missing)?;
        let adapter = supplier_profiles::adapter_code(adapter_id).await?.ok_or_else(missing)?;

        let configuration = match &form.configuration {
            Some(configuration) => configuration.get(),
            None => "{}",
        };
        let settings: BTreeMap<String, Value> = serde_json::from_str(configuration).map_err(|_| unusable())?;
        let mut login = None;
        let credentials = match (form.secret, form.remove_secret) {
            (Some(_), true) => return Err(unusable()),
            (Some(secret), false) => {
                let secret: Secret = serde_json::from_value(secret).map_err(|_| unusable())?;
                if secret.values().all(|value| value.trim().is_empty()) {
                    return Err(unusable());
                }
                let key_version = key_version(form.secret_key_version)?;
                let sealed = self.seal(&serde_json::to_vec(&secret)?, key_version);
                login = Some(secret);
                Credentials::Replace(sealed)
            }
            (None, true) => Credentials::Remove,
            (None, false) => {
                login = self.main_login(operator, supplier_id, adapter_id).await?;
                Credentials::Keep
            }
        };
        check_settings(&adapter, &settings)?;

        let enabled = form.enabled.unwrap_or(true);
        // Bookings and drivers call a supplier by its code, so without one nothing could use the profile.
        if enabled && supplier.status == "active" && supplier.code.is_empty() {
            let message = "the supplier has no code yet; give it one before you enable a profile";
            return Err(refused(ApiError::conflict(message)));
        }
        let can_sign_in = login.is_some_and(|login| is_complete(&adapter, &login));
        if enabled && !can_sign_in && supplier.status == "active" {
            let message = "an enabled profile needs its adapter's credentials; send them, or disable the profile to \
                           remove them";
            return Err(invalid("secret", message));
        }

        let change = ProfileChange {
            enabled,
            endpoint: form.endpoint.unwrap_or_default(),
            configuration: configuration.to_owned(),
            credentials,
        };
        supplier_profiles::save(supplier_id, adapter_id, &change, &operator.name).await?;
        let profiles = supplier_profiles::of_supplier(supplier_id).await?;
        let saved = profiles.into_iter().find(|profile| profile.adapter_id == adapter_id);
        saved.ok_or_else(missing)
    }

    /// The credentials of a supplier by adapter, or of one profile. Every look at them is noted.
    pub async fn credentials(
        &self,
        operator: &Operator,
        supplier_id: i64,
        adapter_id: Option<i64>,
    ) -> Result<BTreeMap<String, Secret>> {
        require_organization(operator, "reading credentials")?;
        let mut sealed = supplier_profiles::sealed(operator.organization_id, supplier_id).await?;
        sealed.retain(|profile| adapter_id.is_none_or(|adapter_id| adapter_id == profile.adapter_id));
        if sealed.is_empty() {
            let what = if adapter_id.is_some() { "profile" } else { "supplier" };
            let message = format!("no credentials configured for this {what}");
            return Err(refused(ApiError::not_found(message)));
        }

        let mut credentials = BTreeMap::new();
        for profile in sealed {
            let secret = self.open(&profile)?;
            let mut fields: Vec<String> = secret.keys().cloned().collect();
            if fields.is_empty() {
                fields.push("secret".to_owned());
            }
            let organization_id = operator.organization_id;
            supplier_profiles::note_read(
                organization_id,
                supplier_id,
                profile.profile_id,
                &fields,
                &operator.name,
            )
            .await?;
            credentials.insert(profile.adapter_code, secret);
        }
        Ok(credentials)
    }

    /// The credentials of a profile, for a check only. `None` when it has none.
    pub(crate) async fn main_login(
        &self,
        operator: &Operator,
        supplier_id: i64,
        adapter_id: i64,
    ) -> Result<Option<Secret>> {
        let sealed = supplier_profiles::sealed(operator.organization_id, supplier_id).await?;
        let profile = sealed.iter().find(|profile| profile.adapter_id == adapter_id);
        profile.map(|profile| self.open(profile)).transpose()
    }

    fn open(&self, profile: &SealedProfile) -> Result<Secret> {
        let plain = self.sealer.open_parts(&profile.nonce, &profile.ciphertext);
        let plain = plain.map_err(|error| Error::msg(format!("the {} credentials: {error}", profile.adapter_code)))?;
        // The error of a text that is no secret would quote it.
        serde_json::from_slice(&plain)
            .map_err(|_| Error::msg(format!("the {} credentials are no list of texts", profile.adapter_code)))
    }
}

fn unusable() -> Error {
    invalid("profile", "invalid configuration or secret payload")
}

/// The number of the key that credentials are sealed with. There has been one so far.
pub(crate) fn key_version(version: i32) -> Result<i32> {
    match version {
        0 => Ok(1),
        1.. => Ok(version),
        _ => Err(invalid(
            "secret_key_version",
            "secret_key_version must be a positive integer",
        )),
    }
}

/// Whether credentials have everything the protocol signs in with. The names are the spellings the connections read.
fn is_complete(adapter: &str, login: &Secret) -> bool {
    let has_one_of = |names: &[&str]| {
        let mut values = names.iter().filter_map(|name| login.get(*name));
        values.any(|value| !value.trim().is_empty())
    };
    match adapter {
        "expedia" => has_one_of(&["api_key"]) && has_one_of(&["shared_secret"]),
        "iol" => has_one_of(&["code", "username", "user"]) && has_one_of(&["password"]),
        "hyperguest" => has_one_of(&["api_token", "token", "bearer", "api_key"]),
        "juniper" | "juniper_dm" => has_one_of(&["email", "username", "user"]) && has_one_of(&["password"]),
        _ => true,
    }
}

/// Refuses settings that a connection could not be built with.
fn check_settings(adapter: &str, settings: &BTreeMap<String, Value>) -> Result<()> {
    if adapter != "expedia" {
        return Ok(());
    }
    let count = match settings.get("rate_plan_count") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(count)) => count.trim().to_owned(),
        Some(count) => count.to_string(),
    };
    let is_whole = count.bytes().all(|byte| byte.is_ascii_digit());
    let is_possible = is_whole && count.parse().is_ok_and(|count| (1..=MOST_RATE_PLANS).contains(&count));
    if !count.is_empty() && !is_possible {
        let message =
            "rate_plan_count must be a whole number from 1 to 250; leave it empty for Expedia's maximum (250)";
        return Err(invalid("rate_plan_count", message));
    }

    let email = settings
        .get("contact_email")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if !email.is_empty() && !is_plain_address(email) {
        let message = "contact_email must be one e-mail address (name@domain.tld); leave it empty to send the guest's \
                       e-mail";
        return Err(invalid("contact_email", message));
    }
    Ok(())
}

/// Whether a text is one e-mail address without a name in front, at a domain with a dot in it.
fn is_plain_address(email: &str) -> bool {
    let Some((name, domain)) = email.rsplit_once('@') else {
        return false;
    };
    let is_text = |text: &str, others: &str| {
        !text.is_empty()
            && text.split('.').all(|part| !part.is_empty())
            && text.chars().all(|char| char.is_alphanumeric() || others.contains(char))
    };
    is_text(name, ".!#$%&'*+-/=?^_`{|}~") && is_text(domain, ".-") && domain.contains('.')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_login_needs_what_the_protocol_signs_in_with() {
        let is_complete = |adapter: &str, fields: &[(&str, &str)]| {
            let fields = fields
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()));
            is_complete(adapter, &fields.collect())
        };
        assert!(is_complete("expedia", &[("api_key", "k"), ("shared_secret", "s")]));
        assert!(!is_complete("expedia", &[("api_key", "k"), ("shared_secret", " ")]));
        assert!(is_complete("iol", &[("user", "u"), ("password", "p")]));
        assert!(!is_complete("iol", &[("password", "p")]));
        assert!(is_complete("juniper_dm", &[("email", "e"), ("password", "p")]));
        assert!(!is_complete("juniper", &[("email", "e")]));
        assert!(!is_complete("hyperguest", &[("password", "p")]));
        assert!(is_complete("a new one", &[("anything", "a")]));
    }

    #[test]
    fn a_contact_is_one_plain_address() {
        for email in ["desk@hotel.example", "a.b+c@mail.hotel.example"] {
            assert!(is_plain_address(email), "{email}");
        }
        for email in [
            "desk",
            "desk@",
            "@hotel.example",
            "desk@hotel",
            "Desk <desk@hotel.example>",
            "a b@hotel.example",
        ] {
            assert!(!is_plain_address(email), "{email}");
        }
    }
}
