//! The e-mails to agencies: kept in place of a mail provider, and compared with those that the Go service sent.

// Only the test of the e-mails keeps them.
#![allow(dead_code)]

use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use laravel::Result;
use laravel::config::mail::MailerConfig;
use laravel::db;
use laravel::foundation::ApplicationBuilder;
use laravel::mail::{Email, SentMessage, Transport};
use laravel::testing::prelude::*;
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::desk::recorded::{Masks, UNIQUE};
use crate::desk::{builder_at, regex};
use crate::golden;

static SENT: Mutex<Vec<Value>> = Mutex::new(Vec::new());

/// What no reader sees: the space between two elements, and how far the paragraphs are apart.
static SPACE: LazyLock<Regex> = LazyLock::new(|| regex(r">\s+<|;margin(?:-top)?:[^;\x22]*"));

/// A mail provider that keeps what it gets, and refuses everything for one address.
struct Kept;

impl Transport for Kept {
    async fn send(&self, email: &Email) -> Result<SentMessage> {
        let to: Vec<&str> = email.to().iter().map(|to| to.email()).collect();
        let mut files = Vec::new();
        for file in email.attachments() {
            assert_eq!(file.mime_type(), "application/pdf");
            assert!(file.bytes().await?.starts_with(b"%PDF-"));
            files.push(file.file_name().to_owned());
        }
        let mut mail = json!({
            "to": to,
            "subject": email.subject(),
            "text": email.text(),
            "html": email.html(),
            "tag": email.tags()[0].1,
            "files": files,
        });
        if let [reply_to] = email.reply_to() {
            mail["reply_to"] = reply_to.email().into();
        }
        SENT.lock().unwrap().push(mail);
        if to.contains(&"bounce@parity.example") {
            return Err(laravel::Error::msg("mailgun: 400 made up <refusal>"));
        }
        Ok(SentMessage::new("<made-up@parity.example>"))
    }
}

/// Takes out the e-mails to suppliers that were sent since the last time.
pub fn wishes() -> Vec<Value> {
    let mut sent = SENT.lock().unwrap();
    let wishes = sent.extract_if(.., |mail| mail["tag"] == "booking-change-request");
    let wishes = wishes.map(|mut mail| {
        // They are plain letters.
        assert_eq!(mail["html"].take(), Value::Null);
        mail.as_object_mut()
            .unwrap()
            .retain(|name, _| name != "html" && name != "files");
        mail
    });
    wishes.collect()
}

/// The application on the clone, whose e-mails are kept here.
pub fn app_at(moment: &str) -> Application {
    keep_letters(builder_at(moment))
}

pub fn keep_letters(app: ApplicationBuilder) -> Application {
    let app = app.with_config(|config, _| {
        config.mail.add_mailer("kept", MailerConfig::custom("kept"));
        config.mail.default = "kept".to_owned();
    });
    app.with_services(|services| {
        services.mail().extend("kept", async |_, _| Ok(Kept));
    })
    .create()
}

/// An e-mail of the Go service with what its journal says about it.
#[derive(Deserialize)]
pub struct Letter {
    noted: Value,
    #[serde(flatten)]
    mail: Value,
}

/// The journal as far as it has been read.
#[derive(Default)]
pub struct Journal {
    last: i64,
    /// Those that only we send.
    pub ours: usize,
}

impl Journal {
    /// Compares the e-mails since the last time. Nobody waits for an e-mail, so they can come after the answer. One
    /// that the Go service does not send and that comes even later is found with the next step.
    pub async fn differences(&mut self, theirs: &[Letter], go: &mut Masks, rust: &mut Masks) -> Result<Vec<String>> {
        let mut noted = Vec::new();
        for _ in 0..5000 {
            noted.extend(self.read(theirs).await?);
            if noted.len() >= theirs.len() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        let sent = std::mem::take(&mut *SENT.lock().unwrap());
        let sent = sent.into_iter().filter(|mail| !is_only_ours(mail, &noted)).collect();
        let theirs_noted = theirs.iter().map(|letter| letter.noted.clone()).collect();
        let theirs_sent = theirs.iter().map(|letter| letter.mail.clone()).collect();
        let theirs = json!({"sent": in_order(theirs_sent), "noted": in_order(theirs_noted)});
        let ours = json!({"sent": in_order(sent), "noted": in_order(noted)});
        Ok(golden::differences(&go.value(&theirs), &rust.value(&ours)))
    }

    async fn read(&mut self, theirs: &[Letter]) -> Result<Vec<Value>> {
        let last = self.last;
        let rows = db::query!(
            "SELECT n.id, b.replaces_booking_id IS NOT NULL,
                    (jsonb_build_object('agency_id', n.agency_id, 'booking_id', n.booking_id, 'kind', n.kind,
                        'recipients', n.recipients, 'language', n.language, 'status', n.status,
                        'provider_id', n.provider_id, 'error', n.error)
                    || CASE WHEN n.offer_id IS NULL THEN '{{}}' ELSE jsonb_build_object('offer_id', n.offer_id) END)::text
             FROM own_portal.retail_notifications n LEFT JOIN own_portal.retail_bookings b ON b.id = n.booking_id
             WHERE n.agency_id >= 9000000 AND n.id > {last} ORDER BY n.id"
        );
        let mut noted = Vec::new();
        for (id, is_change, row) in rows.select_as::<(i64, bool, String)>().await? {
            self.last = id;
            let row: Value = serde_json::from_str(&row)?;
            // The Go service says nothing about a changed booking whose old one was gone when the hotel said yes.
            let is_known = theirs
                .iter()
                .any(|letter| letter.noted["booking_id"] == row["booking_id"]);
            if is_change && row["kind"] == "booking_confirmed" && !is_known {
                self.ours += 1;
            } else {
                noted.push(row);
            }
        }
        Ok(noted)
    }
}

fn is_only_ours(mail: &Value, noted: &[Value]) -> bool {
    let is_noted = |row: &Value| mail["tag"] == format!("retail-{}", row["kind"].as_str().unwrap().replace('_', "-"));
    mail["tag"] == "retail-booking-confirmed" && !noted.iter().any(is_noted)
}

/// Letters of one step can leave in any order. They are sorted without what is new each time, and as a reader sees them.
fn in_order(letters: Vec<Value>) -> Vec<Value> {
    let mut letters: Vec<Value> = letters.into_iter().map(as_read).collect();
    letters.sort_by_cached_key(|letter| UNIQUE.replace_all(&letter.to_string(), "").into_owned());
    letters
}

/// Go calls the total "Tutar" in its Turkish e-mails and "Toplam" on its Turkish papers, and we use one word for both.
/// It keeps the spaces around an address when it writes about the credit.
fn as_read(mut letter: Value) -> Value {
    if let Some(recipients) = letter["recipients"].as_str() {
        let recipients: Vec<&str> = recipients.split(',').map(str::trim).collect();
        letter["recipients"] = recipients.join(",").into();
    }
    for address in letter["to"].as_array_mut().into_iter().flatten() {
        // The domain of an address goes out in small letters.
        *address = address.as_str().unwrap().trim().to_lowercase().into();
    }
    // Go asks for the mailbox of an agency in no order. It also writes to the empty address of one that has none.
    if letter["kind"] == "invoice_uploaded" || letter["tag"] == "retail-invoice-uploaded" {
        if let Some(recipients) = letter["recipients"].as_str() {
            let mut recipients: Vec<&str> = recipients.split(',').filter(|address| !address.is_empty()).collect();
            recipients.sort_unstable();
            letter["recipients"] = recipients.join(",").into();
        }
        if let Some(to) = letter["to"].as_array_mut() {
            to.retain(|address| address != "");
            to.sort_by_key(Value::to_string);
        }
    }
    if let Some(text) = letter["text"].as_str() {
        letter["text"] = text.replace("\nTutar: ", "\nToplam: ").into();
    }
    if let Some(html) = letter["html"].as_str() {
        let html = SPACE.replace_all(
            html.trim(),
            |found: &regex::Captures| if found[0].starts_with('>') { "><" } else { "" },
        );
        let html = html.replace(">Tutar<", ">Toplam<");
        let signs = [
            ("&#39;", "'"),
            ("&#x27;", "'"),
            ("&#039;", "'"),
            ("&#34;", "\""),
            ("&quot;", "\""),
            ("&#x2f;", "/"),
        ];
        let html = signs.iter().fold(html, |html, (sign, plain)| html.replace(sign, plain));
        letter["html"] = html.into();
    }
    letter
}
