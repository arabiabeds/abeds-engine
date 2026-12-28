//! E-mail. The variables are the Go service's, next to the framework's own.
//!
//! `MAILGUN_API_KEY` alone decides whether an e-mail leaves: without it everything stays in the log, which
//! is what every deployment does that is not the live one.

use laravel::config::mail::{Mail, MailerConfig};
use laravel::config::{self, Env, Section};
use laravel::mail::Address;

/// The mailer, and the driver behind it.
pub const MAILGUN: &str = "mailgun";

/// It has no `Debug`, because it holds a key.
#[derive(Clone, Section)]
pub struct Mailgun {
    #[env("MAILGUN_API_KEY", default = "")]
    pub key: String,

    /// The domain at Mailgun that sends.
    #[env("MAILGUN_DOMAIN", default = "")]
    pub domain: String,

    /// An account in the European Union has another address.
    #[env("MAILGUN_BASE_URL", default = "https://api.mailgun.net")]
    pub base_url: String,
}

#[config::section]
fn mail(env: &Env) -> Mail {
    let mut mail = Mail::from_env(env);
    let text = |name| env.get::<String>(name).unwrap_or_default().trim().to_owned();
    if text("MAILGUN_API_KEY").is_empty() {
        return mail;
    }
    MAILGUN.clone_into(&mut mail.default);
    mail.add_mailer(MAILGUN, MailerConfig::custom(MAILGUN));
    mail.from = match text("MAIL_FROM").as_str() {
        "" => Address::new(format!("no-reply@{}", text("MAILGUN_DOMAIN"))).with_name("ArabiaBeds"),
        from => sender(from),
    };
    mail
}

/// Reads `Name <address>`, or an address alone.
fn sender(from: &str) -> Address {
    match from.strip_suffix('>').and_then(|from| from.rsplit_once('<')) {
        Some((name, address)) => Address::new(address.trim()).with_name(name.trim().trim_matches('"')),
        None => Address::new(from),
    }
}
