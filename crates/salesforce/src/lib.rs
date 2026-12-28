//! Salesforce, where our staff works: what we ask it, and what we add to it.
//!
//! [`Salesforce`] signs in by itself with the first request, and once more when a session is over. It knows nothing of
//! what is asked: the objects and their fields belong to whoever calls it. [`Desk`] knows only how a Case is opened once.

mod desk;
mod sign_in;

use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;
use laravel::http::client::{self, PendingRequest, Response};
use laravel::{Error, Result};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::Mutex;

pub use self::desk::{Case, Desk, Queue};
pub use self::sign_in::{Account, Credentials};
use self::sign_in::{Session, SignIn};

const PATIENCE: Duration = Duration::from_secs(60);
const UNAUTHORIZED: u16 = 401;

pub struct Salesforce {
    account: SignIn,
    /// `None` before the first request.
    session: Mutex<Option<Arc<Session>>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page<T> {
    /// Where the next page is, without the host. The last page has none.
    next_records_url: Option<String>,
    records: Vec<T>,
}

#[derive(Deserialize)]
struct Created {
    id: Option<String>,
    success: bool,
}

impl Salesforce {
    /// Fails when the key of the account is none. Nothing is asked yet.
    pub fn new(account: Account) -> Result<Self> {
        Ok(Self {
            account: SignIn::new(account)?,
            session: Mutex::new(None),
        })
    }

    /// Every record that a query in Salesforce's own language finds. Texts from outside go in with [`quoted`].
    pub async fn query<T: DeserializeOwned>(&self, query: &str) -> Result<Vec<T>> {
        let first = self.send(|session| {
            let address = format!("{}{}", session.address, self.account.data("/query"));
            client::get(address).query([("q", query)])
        });
        let mut page: Page<T> = first.await?.json()?;
        let mut records = page.records;
        while let Some(path) = page.next_records_url {
            let next = self.send(|session| client::get(format!("{}{path}", session.address)));
            page = next.await?.json()?;
            records.append(&mut page.records);
        }
        Ok(records)
    }

    /// The id of the first record that a query finds.
    pub async fn id_of(&self, query: &str) -> Result<Option<String>> {
        #[derive(Deserialize)]
        struct Record {
            #[serde(rename = "Id")]
            id: String,
        }
        let records: Vec<Record> = self.query(query).await?;
        Ok(records.into_iter().next().map(|record| record.id))
    }

    /// Adds a record and returns its id. An `OwnerId` among the fields stays: without the header the rules of the
    /// organization would give a Case to somebody else.
    pub async fn create(&self, object: &str, fields: &Value) -> Result<String> {
        let answer = self.send(|session| {
            let path = self.account.data(&format!("/sobjects/{object}"));
            let request = client::post(format!("{}{path}", session.address)).json(fields);
            if fields.get("OwnerId").is_some() {
                request.header("sforce-auto-assign", "false")
            } else {
                request
            }
        });
        let answer = answer.await?;
        let created: Created = answer.json()?;
        created.id.filter(|_| created.success).ok_or_else(|| refused(&answer))
    }

    /// Sends a request, and once more after signing in again when the session was over.
    async fn send(&self, request: impl Fn(&Session) -> PendingRequest) -> Result<Response> {
        let mut session = self.session(None).await?;
        let mut answer = ask(request(&session), &session).await?;
        if answer.status().as_u16() == UNAUTHORIZED {
            session = self.session(Some(&session)).await?;
            answer = ask(request(&session), &session).await?;
        }
        if answer.successful() {
            Ok(answer)
        } else {
            Err(refused(&answer))
        }
    }

    /// The session everybody uses. `over` is one that no longer works: of all who found that out one signs in again.
    async fn session(&self, over: Option<&Arc<Session>>) -> Result<Arc<Session>> {
        let mut current = self.session.lock().await;
        if let Some(session) = &*current
            && over.is_none_or(|over| !Arc::ptr_eq(over, session))
        {
            return Ok(session.clone());
        }
        let session = Arc::new(self.account.sign_in().await?);
        *current = Some(session.clone());
        Ok(session)
    }
}

async fn ask(request: PendingRequest, session: &Session) -> Result<Response> {
    let answer = request.token(&session.token).timeout(PATIENCE).await;
    answer.map_err(|error| Error::msg(format!("salesforce: {error}")))
}

/// Why Salesforce did not do it, in its own words. They go into the log and never to a customer.
fn refused(answer: &Response) -> Error {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Reason {
        #[serde(rename = "errorCode", alias = "statusCode", alias = "error")]
        code: String,
        #[serde(alias = "error_description")]
        message: String,
        errors: Vec<Reason>,
    }

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Reasons {
        Many(Vec<Reason>),
        One(Reason),
    }

    let status = answer.status().as_u16();
    let reason = match answer.json() {
        Ok(Reasons::Many(reasons)) => reasons.into_iter().next(),
        Ok(Reasons::One(mut reason)) if !reason.errors.is_empty() => Some(reason.errors.swap_remove(0)),
        Ok(Reasons::One(reason)) => Some(reason),
        Err(_) => None,
    };
    let Reason { code, message, .. } = reason.unwrap_or_default();
    Error::msg(format!("salesforce: {status} {code} {message}").trim_end().to_owned())
}

/// A text as a query takes it, with its quotes.
#[must_use]
pub fn quoted(text: &str) -> String {
    let text = text.replace('\\', r"\\").replace('\'', r"\'");
    format!("'{text}'")
}

/// A moment the way Salesforce writes one: `2026-02-03T04:05:06.000+0000`.
#[must_use]
pub fn parse_moment(text: &str) -> Option<Timestamp> {
    text.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_cannot_end_a_query() {
        assert_eq!(quoted(r"O'Neil \' OR Id != '"), r"'O\'Neil \\\' OR Id != \''");
    }

    #[test]
    fn a_moment_has_no_colon_in_its_offset() {
        let moment = parse_moment("2026-02-03T04:05:06.000+0000").unwrap();
        assert_eq!(moment.to_string(), "2026-02-03T04:05:06Z");
        assert_eq!(parse_moment(""), None);
    }
}
