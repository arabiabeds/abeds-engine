//! Sends the framework's e-mails through Mailgun, which it has no transport for itself.
//!
//! Copies and own headers are refused and not dropped: nothing here sends any yet, and an e-mail without them would
//! look sent.

use std::time::Duration;

use laravel::container::Registrar;
use laravel::http::client::{self, Attachment};
use laravel::mail::{Email, SentMessage, Transport};
use laravel::{Error, Result};
use serde::Deserialize;

use crate::config::mail::{MAILGUN, Mailgun};

const TIMEOUT: Duration = Duration::from_secs(30);

pub fn register(services: &mut Registrar) {
    services.mail().extend(MAILGUN, async |application, _| {
        Ok(MailgunTransport(application.config().section::<Mailgun>().clone()))
    });
}

/// A key without a domain is a mistake that would only show when the first e-mail is due.
pub fn check(settings: &Mailgun) -> Result<()> {
    if !settings.key.trim().is_empty() && settings.domain.trim().is_empty() {
        return Err(Error::msg("MAILGUN_API_KEY is set without MAILGUN_DOMAIN"));
    }
    Ok(())
}

struct MailgunTransport(Mailgun);

#[derive(Default, Deserialize)]
struct Accepted {
    #[serde(default)]
    id: String,
}

impl Transport for MailgunTransport {
    async fn send(&self, email: &Email) -> Result<SentMessage> {
        let Mailgun { key, domain, base_url } = &self.0;
        if !(email.cc().is_empty() && email.bcc().is_empty() && email.headers().is_empty()) {
            return Err(Error::msg("the Mailgun transport sends no copies or headers yet"));
        }
        let mut form = vec![("from", email.from().to_string())];
        form.extend(email.to().iter().map(|to| ("to", to.to_string())));
        form.push(("subject", email.subject().to_owned()));
        form.extend(email.text().map(|text| ("text", text.to_owned())));
        form.extend(email.html().map(|html| ("html", html.to_owned())));
        form.extend(email.reply_to().iter().map(|to| ("h:Reply-To", to.to_string())));
        form.extend(email.tags().iter().map(|(_, tag)| ("o:tag", tag.clone())));

        let url = format!(
            "{}/v3/{}/messages",
            base_url.trim().trim_end_matches('/'),
            domain.trim()
        );
        let mut request = client::post(url)
            .basic_auth("api", key.trim())
            .form(form)
            .timeout(TIMEOUT);
        for file in email.attachments() {
            let contents = Attachment::from_data(file.bytes().await?, file.file_name());
            request = request.attach("attachment", contents.mime(file.mime_type()));
        }
        let response = request.send().await?;
        if !response.successful() {
            let (status, answer) = (response.status(), response.text());
            return Err(Error::msg(format!("mailgun: {} {}", status.as_u16(), answer.trim())));
        }
        // It is on its way, whether or not we can read by what name.
        let accepted: Accepted = response.json().unwrap_or_default();
        Ok(SentMessage::new(accepted.id))
    }
}
