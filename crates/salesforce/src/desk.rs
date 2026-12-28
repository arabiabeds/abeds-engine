//! Cases, the tickets that our staff works with.
//!
//! Whoever opens one begins its subject with a reference of its own and looks for that first. So a crash after
//! Salesforce has a Case and before we know it does not make a second one.

use std::sync::Arc;

use laravel::{Error, Result};
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::OnceCell;

use crate::{Salesforce, quoted};

/// What our staff calls work on a booking.
const RECORD_TYPE: &str = "Operation_Support";
/// In letters.
const MAX_SUBJECT: usize = 240;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub struct Case {
    pub id: String,
    /// What our staff calls it.
    #[serde(rename = "CaseNumber")]
    pub number: Option<String>,
}

#[derive(Deserialize)]
struct Number {
    #[serde(rename = "CaseNumber")]
    number: Option<String>,
}

/// Where Cases are opened. It asks only once for what does not change.
pub struct Desk {
    salesforce: Arc<Salesforce>,
    record_type: OnceCell<String>,
}

/// Who gets a Case, by the name of the queue in Salesforce.
pub struct Queue {
    name: String,
    id: OnceCell<String>,
}

impl Queue {
    /// With an empty name Salesforce decides by its own rules.
    #[must_use]
    pub fn new(name: &str) -> Self {
        Self {
            name: name.trim().to_owned(),
            id: OnceCell::new(),
        }
    }
}

impl Desk {
    #[must_use]
    pub fn new(salesforce: Arc<Salesforce>) -> Self {
        Self {
            salesforce,
            record_type: OnceCell::new(),
        }
    }

    /// The Case that an earlier try has opened. `reference` must have no sign that means something in a pattern.
    pub async fn find(&self, reference: &str) -> Result<Option<Case>> {
        let query = format!(
            "SELECT Id, CaseNumber FROM Case WHERE Subject LIKE {} AND CreatedDate = LAST_N_DAYS:90
             ORDER BY CreatedDate LIMIT 1",
            quoted(&format!("%{reference}%"))
        );
        Ok(self.salesforce.query(&query).await?.into_iter().next())
    }

    /// Opens a Case with these fields. A subject that is too long is cut.
    pub async fn open(&self, subject: &str, mut fields: Value) -> Result<Case> {
        fields["Subject"] = subject.chars().take(MAX_SUBJECT).collect::<String>().into();
        fields["RecordTypeId"] = self.record_type().await?.into();
        let id = self.salesforce.create("Case", &fields).await?;
        let query = format!("SELECT CaseNumber FROM Case WHERE Id = {}", quoted(&id));
        // It is there, whatever becomes of this question.
        let numbers = self.salesforce.query::<Number>(&query).await.unwrap_or_default();
        let number = numbers.into_iter().next().and_then(|case| case.number);
        Ok(Case { id, number })
    }

    /// `None` for one without a name.
    pub async fn id_of<'a>(&self, queue: &'a Queue) -> Result<Option<&'a str>> {
        if queue.name.is_empty() {
            return Ok(None);
        }
        let find = || async {
            let query = format!(
                "SELECT Id FROM Group WHERE Type = 'Queue' AND DeveloperName = {} LIMIT 1",
                quoted(&queue.name)
            );
            let id = self.salesforce.id_of(&query).await?;
            id.ok_or_else(|| Error::msg(format!("salesforce: there is no queue {}", queue.name)))
        };
        Ok(Some(queue.id.get_or_try_init(find).await?))
    }

    async fn record_type(&self) -> Result<&str> {
        let find = || async {
            let query = format!(
                "SELECT Id FROM RecordType WHERE SobjectType = 'Case' AND DeveloperName = {} LIMIT 1",
                quoted(RECORD_TYPE)
            );
            let id = self.salesforce.id_of(&query).await?;
            id.ok_or_else(|| Error::msg(format!("salesforce: there is no record type {RECORD_TYPE}")))
        };
        Ok(self.record_type.get_or_try_init(find).await?)
    }
}
