//! What an agency brings to our staff, whether it is a dispute or a support ticket: its life, and the Case in
//! Salesforce that our staff works with.
//!
//! ```text
//!   here                                      Salesforce
//!   new                      ── open ──>      Case, status New
//!   comments and files       ── tell ──>      comments our staff reads, files
//!   status, staff's comments <── ask ──       status, published comments
//! ```
//!
//! [`RetailService::look_after_cases`] is one round of all three. Nothing of it happens while an agency waits, and what
//! fails is tried again in a later round.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use abeds_db::retail_cases::{self, Kind, UntoldComment, UntoldFile};
use abeds_db::{Error, Result, retail_disputes, retail_support};
use abeds_salesforce::{Case, Desk, Salesforce, parse_moment, quoted};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;
use serde_json::json;

use crate::{RetailService, disputes, support};

/// How much one round does of each.
const COMMENTS_AT_ONCE: i64 = 200;
const FILES_AT_ONCE: i64 = 25;
/// Their ids stand in one query.
const QUESTIONS_AT_ONCE: i64 = 100;

/// In letters.
const MAX_DESCRIPTION: usize = 32_000;
/// In bytes. Salesforce refuses a comment that is longer.
const MAX_COMMENT: usize = 4000;

/// While it is open the agency can add to it.
pub(crate) fn is_open(status: &str) -> bool {
    !matches!(status, "resolved" | "rejected")
}

/// What comes next, as the pages know it: `review` before anybody looked at it, `wait` while our staff works on it,
/// `reply` when they ask the agency, and `none` at its end.
pub(crate) fn next_step(status: &str) -> &'static str {
    match status {
        "open" => "review",
        "in_review" => "wait",
        "awaiting_agency" => "reply",
        _ => "none",
    }
}

/// Our word for the status of a Case. One that is new to us only says whether it is over.
fn status_of(case_status: &str, is_closed: bool) -> &'static str {
    match case_status {
        "New" | "Re-Open" | "To be Re-opened" => "open",
        "Assigned" | "Pending Internal" | "Pending Supplier" => "in_review",
        "Pending Customer" | "Waiting Agent Action" => "awaiting_agency",
        "Closed" | "Rebooked" | "Automated" => "resolved",
        "Cancelled" | "Expired" | "Merged" => "rejected",
        _ if is_closed => "resolved",
        _ => "in_review",
    }
}

/// Where our staff works.
pub struct Cases {
    salesforce: Arc<Salesforce>,
    desk: Desk,
    owners: CaseOwners,
}

/// The queues in Salesforce that get the Cases. With an empty id Salesforce decides by its own rules.
#[derive(Clone, Debug, Default)]
pub struct CaseOwners {
    pub disputes: String,
    pub tickets: String,
}

/// What a new Case says.
pub(crate) struct NewCase {
    /// Begins with the reference, by which the Case is found again.
    pub token: String,
    pub title: String,
    pub description: String,
    pub itinerary_id: Option<String>,
}

/// A Case or a comment, with the fields we ask for.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Record {
    id: String,
    status: Option<String>,
    is_closed: bool,
    parent_id: String,
    comment_body: Option<String>,
    created_date: String,
}

impl RetailService {
    /// One round: opens the Cases that are missing, tells them what is new, and asks how they stand. A failure of one
    /// part does not hold up the next.
    pub async fn look_after_cases(&self) -> Result<()> {
        let Some(cases) = &self.cases else { return Ok(()) };
        let mut outcome = Ok(());
        for kind in [Kind::Dispute, Kind::Ticket] {
            outcome = outcome.and(cases.open(kind).await);
            outcome = outcome.and(cases.tell_comments(kind).await);
            if kind == Kind::Dispute {
                outcome = outcome.and(cases.tell_files().await);
            }
            outcome = outcome.and(cases.ask(kind).await);
        }
        outcome
    }

    /// The page of a Case. `None` when nobody said where Salesforce is.
    pub(crate) fn case_page(&self, id: &str) -> Option<String> {
        let site = Some(&self.case_site).filter(|site| !site.is_empty())?;
        Some(format!("{site}/lightning/r/Case/{id}/view"))
    }
}

impl Cases {
    #[must_use]
    pub fn new(salesforce: Arc<Salesforce>, owners: CaseOwners) -> Self {
        Self {
            desk: Desk::new(salesforce.clone()),
            salesforce,
            owners,
        }
    }

    async fn open(&self, kind: Kind) -> Result<()> {
        while let Some(id) = retail_cases::claim(kind).await? {
            match self.open_one(kind, id).await {
                Ok(case) => {
                    let number = case.number.unwrap_or_default();
                    retail_cases::opened(kind, id, &case.id, &number).await?;
                    tracing::info!(?kind, id, number, "our staff has a new Case");
                }
                Err(error) => {
                    tracing::warn!(%error, ?kind, id, "a Case could not be opened and is tried again later");
                    retail_cases::not_opened(kind, id, &error.to_string()).await?;
                }
            }
        }
        Ok(())
    }

    async fn open_one(&self, kind: Kind, id: i64) -> Result<Case> {
        let (case, owner) = match kind {
            Kind::Dispute => (
                retail_disputes::find(id).await?.map(disputes::case_of),
                &self.owners.disputes,
            ),
            Kind::Ticket => (
                retail_support::ticket_for_staff(id).await?.map(support::case_of),
                &self.owners.tickets,
            ),
        };
        let case = case.ok_or_else(|| Error::msg("it is gone"))?;
        if let Some(before) = self.desk.find(&case.token).await? {
            return Ok(before);
        }

        let mut fields = json!({
            "Origin": "Web",
            "Cause__c": "Other",
            "Description": support::clipped(&case.description, MAX_DESCRIPTION - 1),
        });
        if let Some(itinerary_id) = &case.itinerary_id {
            // The description names the booking too, so a Case without the link is good enough.
            let query = format!(
                "SELECT Id FROM Booking__c WHERE Code__c = {} LIMIT 1",
                quoted(itinerary_id)
            );
            if let Ok(Some(booking)) = self.salesforce.id_of(&query).await {
                fields["Booking__c"] = booking.into();
            }
        }
        if !owner.is_empty() {
            fields["OwnerId"] = owner.as_str().into();
        }
        self.desk.open(&format!("{} {}", case.token, case.title), fields).await
    }

    /// The comments of a Case keep their order: when one of them fails the later ones wait.
    async fn tell_comments(&self, kind: Kind) -> Result<()> {
        let mut stuck = HashSet::new();
        for comment in retail_cases::untold_comments(kind, COMMENTS_AT_ONCE).await? {
            if stuck.contains(&comment.case_id) {
                continue;
            }
            match self.tell_comment(&comment).await {
                Ok(id) => retail_cases::comment_told(kind, comment.id, &id).await?,
                Err(error) => {
                    tracing::warn!(%error, ?kind, comment.id, "a Case does not have a comment yet");
                    stuck.insert(comment.case_id);
                }
            }
        }
        Ok(())
    }

    /// Returns the id of the comment, or that of its last part.
    async fn tell_comment(&self, comment: &UntoldComment) -> Result<String> {
        let text = format!("{} (agency):\n{}", comment.author, comment.body);
        let mut id = String::new();
        for part in parts(&text, MAX_COMMENT) {
            // What is published comes back to us as a comment of our staff.
            let fields = json!({"ParentId": comment.case_id, "CommentBody": part, "IsPublished": false});
            id = self.salesforce.create("CaseComment", &fields).await?;
        }
        Ok(id)
    }

    async fn tell_files(&self) -> Result<()> {
        for file in retail_cases::untold_files(FILES_AT_ONCE).await? {
            match self.tell_file(&file).await {
                Ok(version_id) => retail_cases::file_told(file.id, &version_id).await?,
                Err(error) => tracing::warn!(%error, file.id, "a Case does not have a file yet"),
            }
        }
        Ok(())
    }

    async fn tell_file(
        &self,
        UntoldFile {
            id,
            dispute_id,
            case_id,
        }: &UntoldFile,
    ) -> Result<String> {
        let file = retail_disputes::file(*dispute_id, *id).await?;
        let file = file.ok_or_else(|| Error::msg("it is gone"))?;
        let title = file
            .filename
            .rsplit_once('.')
            .map_or(&*file.filename, |(title, _)| title);
        let fields = json!({
            "Title": title,
            "PathOnClient": file.filename,
            "VersionData": STANDARD.encode(&file.data),
            // A new file that is published to a record is linked to it.
            "FirstPublishLocationId": case_id,
        });
        self.salesforce.create("ContentVersion", &fields).await
    }

    /// Brings back what our staff did.
    async fn ask(&self, kind: Kind) -> Result<()> {
        let open = retail_cases::open(kind, QUESTIONS_AT_ONCE).await?;
        if open.is_empty() {
            return Ok(());
        }
        let ids: Vec<_> = open.iter().map(|open| quoted(&open.case_id)).collect();
        let ids = ids.join(",");
        let query = format!("SELECT Id, Status, IsClosed FROM Case WHERE Id IN ({ids})");
        let cases: Vec<Record> = self.salesforce.query(&query).await?;
        let cases: HashMap<_, _> = cases.iter().map(|case| (&*case.id, case)).collect();
        let query = format!(
            "SELECT Id, ParentId, CommentBody, CreatedDate FROM CaseComment
             WHERE IsPublished = true AND ParentId IN ({ids}) ORDER BY CreatedDate"
        );
        let comments: Vec<Record> = self.salesforce.query(&query).await?;

        for open in &open {
            let before = open.case_status.as_deref().unwrap_or_default();
            // One that was deleted, or that we may not see, stays as it is.
            let Some(case) = cases.get(&*open.case_id) else {
                retail_cases::asked(kind, open.id, &open.status, before).await?;
                continue;
            };
            for comment in comments.iter().filter(|comment| comment.parent_id == open.case_id) {
                let Some(at) = parse_moment(&comment.created_date) else {
                    continue;
                };
                let body = comment.comment_body.as_deref().unwrap_or_default();
                if !body.is_empty() {
                    retail_cases::heard(kind, open.id, &comment.id, body, at).await?;
                }
            }
            let case_status = case.status.as_deref().unwrap_or_default();
            let status = status_of(case_status, case.is_closed);
            if status != open.status {
                tracing::info!(
                    ?kind,
                    open.id,
                    from = open.status,
                    to = status,
                    case_status,
                    "a Case moved on"
                );
            }
            retail_cases::asked(kind, open.id, status, case_status).await?;
        }
        Ok(())
    }
}

/// Cuts a text into parts of at most `most` bytes, between letters.
fn parts(text: &str, most: usize) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let (part, left) = rest.split_at(rest.floor_char_boundary(most));
        rest = left;
        (!part.is_empty()).then_some(part)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_comment_arrives_in_parts() {
        let text = format!("a{}", "ş".repeat(5000));
        let cut: Vec<_> = parts(&text, MAX_COMMENT).collect();
        assert_eq!(
            cut.iter().map(|part| part.len()).collect::<Vec<_>>(),
            [3999, 4000, 2002]
        );
        assert_eq!(cut.concat(), text);
        assert_eq!(parts("short", MAX_COMMENT).collect::<Vec<_>>(), ["short"]);
    }

    #[test]
    fn a_status_we_do_not_know_says_whether_it_is_over() {
        assert_eq!(status_of("Pending Customer", false), "awaiting_agency");
        assert_eq!(status_of("Merged", true), "rejected");
        assert_eq!(
            (status_of("Escalated", false), status_of("Done", true)),
            ("in_review", "resolved")
        );
    }
}
