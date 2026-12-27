//! Sending an e-mail, for both products: to whom it goes, and what became of it.

use abeds_db::change_requests::Delivery;
use laravel::mail::{self, Message};
use laravel::{Result, config, task};

/// Whether e-mails leave this server. Without a mail provider they only stand in the log.
#[must_use]
pub fn leaves() -> bool {
    config().mail.default != "log"
}

/// Sends one e-mail to all of them. Everybody sees who else got it.
pub async fn send(recipients: &[String], message: Message) -> Delivery {
    if recipients.is_empty() {
        return Delivery::Skipped("no recipients".to_owned());
    }
    match mail::to(recipients).send(message).await {
        Err(error) => Delivery::Failed(error.to_string()),
        Ok(_) if !leaves() => Delivery::Skipped(String::new()),
        Ok(sent) => Delivery::Sent(sent.id().unwrap_or_default().to_owned()),
    }
}

/// Does it when nobody waits any more. The server ends after what is under way here.
pub fn later(work: impl Future<Output = Result<()>> + Send + 'static) {
    if let Err(error) = task::background(work) {
        tracing::error!(%error, "an e-mail is not sent, because the server ends");
    }
}

/// The addresses in their order, and nobody twice.
pub fn recipients<'a>(addresses: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut recipients: Vec<String> = Vec::new();
    for address in addresses {
        let address = address.trim();
        let is_known = |known: &String| known.to_lowercase() == address.to_lowercase();
        if !address.is_empty() && !recipients.iter().any(is_known) {
            recipients.push(address.to_owned());
        }
    }
    recipients
}
