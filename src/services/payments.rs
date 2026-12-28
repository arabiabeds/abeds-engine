//! Who charges the cards of the retail site, by the settings.
//!
//! Settings that are only half there stop the start. Otherwise cards would quietly be off, or money would be taken and
//! nobody could read the notice about it.

use std::sync::Arc;

use abeds_payments::{Checkout, Environment, Gateway, Stripe};
use laravel::{Error, Result};

use super::sign_in::serves_https;
use crate::config::payments::Payments;
use crate::config::sites::Sites;

/// `None` when no card can be used.
pub fn gateway(settings: &Payments) -> Result<Option<Arc<dyn Gateway>>> {
    let text = |setting: &str| setting.trim().to_owned();
    let stripe = Stripe {
        secret_key: text(&settings.stripe_secret_key),
        publishable_key: text(&settings.stripe_publishable_key),
        webhook_secret: text(&settings.stripe_webhook_secret),
    };
    if stripe.secret_key.is_empty() != stripe.publishable_key.is_empty() {
        return refuse("STRIPE_SECRET_KEY and STRIPE_PUBLISHABLE_KEY must be set together");
    }
    let has_stripe = !stripe.secret_key.is_empty();
    let checkout = [
        ("CHECKOUT_SECRET_KEY", text(&settings.checkout_secret_key)),
        ("CHECKOUT_PUBLIC_KEY", text(&settings.checkout_public_key)),
        ("CHECKOUT_PROCESSING_CHANNEL_ID", text(&settings.checkout_channel)),
        ("CHECKOUT_WEBHOOK_SECRET", text(&settings.checkout_webhook_secret)),
    ];
    let has_checkout = checkout.iter().any(|(_, value)| !value.is_empty());

    match &*text(&settings.gateway).to_ascii_lowercase() {
        "" if has_stripe || has_checkout => refuse(
            "card gateway keys are set but PAYMENT_GATEWAY is not: set PAYMENT_GATEWAY to checkout or stripe, or \
             clear the keys",
        ),
        "" => Ok(None),
        "stripe" if has_checkout => refuse("CHECKOUT_* variables are set with PAYMENT_GATEWAY=stripe"),
        "stripe" if !has_stripe => refuse("PAYMENT_GATEWAY=stripe needs STRIPE_SECRET_KEY and STRIPE_PUBLISHABLE_KEY"),
        "stripe" => Ok(Some(Arc::new(stripe))),
        "checkout" if has_stripe => refuse("STRIPE_* variables are set with PAYMENT_GATEWAY=checkout"),
        "checkout" => {
            let environment = text(&settings.checkout_environment).to_ascii_lowercase();
            checkout_gateway(checkout, &environment)
        }
        other => refuse(&format!(
            "PAYMENT_GATEWAY must be checkout, stripe or empty, not {other:?}"
        )),
    }
}

fn checkout_gateway(settings: [(&str, String); 4], environment: &str) -> Result<Option<Arc<dyn Gateway>>> {
    if let Some((name, _)) = settings.iter().find(|(_, value)| value.is_empty()) {
        return refuse(&format!(
            "PAYMENT_GATEWAY=checkout needs {name} (all four CHECKOUT_* settings are required together)"
        ));
    }
    let [secret_key, public_key, channel, webhook_secret] = settings.map(|(_, value)| value);
    let environment = match environment {
        "" | "sandbox" => Environment::Sandbox,
        "production" => Environment::Production,
        other => {
            return refuse(&format!(
                "CHECKOUT_ENVIRONMENT must be sandbox or production, not {other:?}"
            ));
        }
    };
    if !channel.starts_with("pc_") {
        return refuse("CHECKOUT_PROCESSING_CHANNEL_ID must start with pc_");
    }
    if !public_key.starts_with("pk_") {
        return refuse("CHECKOUT_PUBLIC_KEY must start with pk_");
    }
    // Bookings would be confirmed and nobody charged.
    if environment == Environment::Production && [&secret_key, &public_key].iter().any(|key| key.contains("_sbox_")) {
        return refuse("CHECKOUT_ENVIRONMENT=production with sandbox keys (sk_sbox_/pk_sbox_)");
    }
    Ok(Some(Arc::new(Checkout {
        secret_key,
        public_key,
        channel,
        webhook_secret,
        environment,
    })))
}

fn refuse<T>(reason: &str) -> Result<T> {
    Err(Error::msg(reason.to_owned()))
}

/// The address of the retail site: its first host. Banks send the browser back to it.
pub fn site(sites: &Sites) -> String {
    let scheme = if serves_https() { "https" } else { "http" };
    let host = sites.retail_hosts().into_iter().next().unwrap_or_default();
    format!("{scheme}://{host}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stripe() -> Payments {
        Payments {
            gateway: " Stripe ".to_owned(),
            stripe_secret_key: "sk_test_1".to_owned(),
            stripe_publishable_key: "pk_test_1".to_owned(),
            ..Payments::default()
        }
    }

    fn checkout() -> Payments {
        Payments {
            gateway: "checkout".to_owned(),
            checkout_secret_key: "sk_sbox_1".to_owned(),
            checkout_public_key: "pk_sbox_1".to_owned(),
            checkout_channel: "pc_1".to_owned(),
            checkout_webhook_secret: "secret".to_owned(),
            ..Payments::default()
        }
    }

    fn name(settings: &Payments) -> Option<&'static str> {
        let gateway = gateway(settings).unwrap_or_else(|error| panic!("{error}"));
        gateway.map(|gateway| gateway.name())
    }

    fn refusal(settings: &Payments) -> String {
        gateway(settings).err().expect("these settings are refused").to_string()
    }

    #[test]
    fn the_setting_picks_the_provider() {
        assert_eq!(name(&Payments::default()), None);
        assert_eq!(name(&stripe()), Some("stripe"));
        assert_eq!(name(&checkout()), Some("checkout"));
    }

    #[test]
    fn keys_without_a_provider_stop_the_start() {
        for settings in [stripe(), checkout()] {
            let settings = Payments {
                gateway: String::new(),
                ..settings
            };
            assert!(refusal(&settings).contains("PAYMENT_GATEWAY is not"));
        }
    }

    #[test]
    fn half_of_the_settings_stop_the_start() {
        let mut settings = stripe();
        settings.stripe_publishable_key.clear();
        assert!(refusal(&settings).contains("must be set together"));
        settings.stripe_secret_key.clear();
        assert!(refusal(&settings).contains("needs STRIPE_SECRET_KEY"));

        type Setting = fn(&mut Payments) -> &mut String;
        let needed: [(&str, Setting); 4] = [
            ("CHECKOUT_SECRET_KEY", |all| &mut all.checkout_secret_key),
            ("CHECKOUT_PUBLIC_KEY", |all| &mut all.checkout_public_key),
            ("CHECKOUT_PROCESSING_CHANNEL_ID", |all| &mut all.checkout_channel),
            ("CHECKOUT_WEBHOOK_SECRET", |all| &mut all.checkout_webhook_secret),
        ];
        for (name, setting) in needed {
            let mut settings = checkout();
            " ".clone_into(setting(&mut settings));
            assert!(refusal(&settings).contains(&format!("needs {name} ")), "{name}");
        }
    }

    #[test]
    fn keys_of_both_providers_stop_the_start() {
        let both = Payments {
            gateway: "stripe".to_owned(),
            ..checkout()
        };
        assert!(refusal(&both).contains("CHECKOUT_* variables are set"));
        let both = Payments {
            gateway: "checkout".to_owned(),
            ..stripe()
        };
        assert!(refusal(&both).contains("STRIPE_* variables are set"));
    }

    #[test]
    fn sandbox_keys_are_refused_in_production() {
        let settings = |environment: &str| Payments {
            checkout_environment: environment.to_owned(),
            ..checkout()
        };
        assert_eq!(name(&settings("sandbox")), Some("checkout"));
        assert!(refusal(&settings("production")).contains("sandbox keys"));
        assert!(refusal(&settings("live")).contains("sandbox or production"));
        let live = Payments {
            checkout_secret_key: "sk_1".to_owned(),
            checkout_public_key: "pk_1".to_owned(),
            ..settings("Production")
        };
        assert_eq!(name(&live), Some("checkout"));
    }

    #[test]
    fn a_misplaced_or_unknown_value_stops_the_start() {
        let settings = Payments {
            checkout_channel: "ch_1".to_owned(),
            ..checkout()
        };
        assert!(refusal(&settings).contains("start with pc_"));
        let settings = Payments {
            checkout_public_key: "sk_sbox_1".to_owned(),
            ..checkout()
        };
        assert!(refusal(&settings).contains("start with pk_"));
        let settings = Payments {
            gateway: "paypal".to_owned(),
            ..Payments::default()
        };
        assert!(refusal(&settings).contains("not \"paypal\""));
    }
}
