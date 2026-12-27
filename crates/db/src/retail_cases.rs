//! What the disputes and the support tickets of agencies have in common: each becomes a Case in Salesforce, where our
//! staff works with it.
//!
//! The rows are the queue. One without a Case waits for it, a comment or a file without an id of Salesforce waits to be
//! told, and one that is still open is asked about. So nothing is lost while Salesforce cannot be reached.

use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, AssertSqlSafe};

/// How long nobody else takes a row that somebody is opening a Case for.
const LEASE: &str = "10 minutes";

/// Which of the two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Dispute,
    Ticket,
}

impl Kind {
    fn table(self) -> &'static str {
        match self {
            Self::Dispute => "own_portal.retail_disputes",
            Self::Ticket => "own_portal.retail_support_tickets",
        }
    }

    fn comments(self) -> &'static str {
        match self {
            Self::Dispute => "own_portal.retail_dispute_messages",
            Self::Ticket => "own_portal.retail_support_ticket_messages",
        }
    }

    /// The column of a comment that names what it is about.
    fn owner(self) -> &'static str {
        match self {
            Self::Dispute => "dispute_id",
            Self::Ticket => "ticket_id",
        }
    }
}

/// Takes the one that has waited for a Case the longest. Another server skips it for ten minutes.
pub async fn claim(kind: Kind) -> Result<Option<i64>> {
    let table = kind.table();
    let sql = format!(
        "UPDATE {table} SET sf_next_attempt_at = now() + interval '{LEASE}'
         WHERE id = (
             SELECT id FROM {table}
             WHERE sf_sync_status = 'pending' AND sf_case_id IS NULL AND sf_next_attempt_at <= now()
             ORDER BY sf_next_attempt_at, id LIMIT 1 FOR UPDATE SKIP LOCKED)
         RETURNING id"
    );
    db::default_connection()?.query(AssertSqlSafe(sql)).scalar().await
}

/// Keeps which Case it became.
pub async fn opened(kind: Kind, id: i64, case_id: &str, number: &str) -> Result<()> {
    let sql = format!(
        "UPDATE {} SET sf_sync_status = 'synced', sf_case_id = $2, sf_case_number = $3, sf_last_error = NULL,
             sf_synced_at = now(), updated_at = now()
         WHERE id = $1",
        kind.table()
    );
    let query = db::default_connection()?.query(AssertSqlSafe(sql));
    query.bind(id).bind(case_id).bind(number).update().await?;
    Ok(())
}

/// Lets it wait: five minutes the first time, twice as long each time after that, and six hours at most.
pub async fn not_opened(kind: Kind, id: i64, error: &str) -> Result<()> {
    let sql = format!(
        "UPDATE {} SET sf_attempts = sf_attempts + 1, sf_last_error = left($2, 1000), updated_at = now(),
             sf_next_attempt_at = now() + least(interval '5 minutes' * 2 ^ least(sf_attempts, 10), interval '6 hours')
         WHERE id = $1",
        kind.table()
    );
    let query = db::default_connection()?.query(AssertSqlSafe(sql));
    query.bind(id).bind(error).update().await?;
    Ok(())
}

/// A comment of an agency that its Case does not have.
#[derive(Clone, Debug, db::FromRow)]
pub struct UntoldComment {
    pub id: i64,
    pub case_id: String,
    pub author: String,
    pub body: String,
}

/// The oldest comments of each Case first.
pub async fn untold_comments(kind: Kind, most: i64) -> Result<Vec<UntoldComment>> {
    let (table, comments, owner) = (kind.table(), kind.comments(), kind.owner());
    let sql = format!(
        "SELECT m.id, c.sf_case_id AS case_id, m.author, m.body FROM {comments} m JOIN {table} c ON c.id = m.{owner}
         WHERE c.sf_case_id IS NOT NULL AND m.sf_comment_id IS NULL AND NOT m.from_operations
         ORDER BY c.updated_at, m.id LIMIT $1"
    );
    let query = db::default_connection()?.query(AssertSqlSafe(sql));
    query.bind(most).select_as().await
}

pub async fn comment_told(kind: Kind, id: i64, comment_id: &str) -> Result<()> {
    let sql = format!("UPDATE {} SET sf_comment_id = $2 WHERE id = $1", kind.comments());
    let query = db::default_connection()?.query(AssertSqlSafe(sql));
    query.bind(id).bind(comment_id).update().await?;
    Ok(())
}

/// A file of a dispute that its Case does not have. Its contents are read when its turn comes: they can be large.
#[derive(Clone, Debug, db::FromRow)]
pub struct UntoldFile {
    pub id: i64,
    pub dispute_id: i64,
    pub case_id: String,
}

pub async fn untold_files(most: i64) -> Result<Vec<UntoldFile>> {
    db::query!(
        "SELECT f.id, f.dispute_id, d.sf_case_id AS case_id FROM own_portal.retail_dispute_attachments f
         JOIN own_portal.retail_disputes d ON d.id = f.dispute_id
         WHERE d.sf_case_id IS NOT NULL AND f.sf_content_version_id IS NULL
         ORDER BY d.updated_at, f.id LIMIT {most}"
    )
    .select_as()
    .await
}

pub async fn file_told(id: i64, version_id: &str) -> Result<()> {
    db::query!("UPDATE own_portal.retail_dispute_attachments SET sf_content_version_id = {version_id} WHERE id = {id}")
        .update()
        .await?;
    Ok(())
}

/// One whose Case our staff has not closed.
#[derive(Clone, Debug, db::FromRow)]
pub struct OpenCase {
    pub id: i64,
    pub case_id: String,
    pub status: String,
    /// The word of Salesforce for it, as it was the last time.
    pub case_status: Option<String>,
}

/// Those that were asked about the longest ago come first.
pub async fn open(kind: Kind, most: i64) -> Result<Vec<OpenCase>> {
    let sql = format!(
        "SELECT id, sf_case_id AS case_id, status, sf_status AS case_status FROM {}
         WHERE sf_case_id IS NOT NULL AND status NOT IN ('resolved', 'rejected') ORDER BY updated_at LIMIT $1",
        kind.table()
    );
    let query = db::default_connection()?.query(AssertSqlSafe(sql));
    query.bind(most).select_as().await
}

/// Keeps what our staff wrote. A comment that is here already is not added again.
pub async fn heard(kind: Kind, id: i64, comment_id: &str, body: &str, at: Timestamp) -> Result<()> {
    let sql = format!(
        "INSERT INTO {} ({}, author, body, from_operations, sf_comment_id, created_at)
         VALUES ($1, 'ArabiaBeds', $2, TRUE, $3, $4) ON CONFLICT DO NOTHING",
        kind.comments(),
        kind.owner()
    );
    let query = db::default_connection()?.query(AssertSqlSafe(sql));
    query.bind(id).bind(body).bind(comment_id).bind(at).insert().await?;
    Ok(())
}

/// Keeps how a Case stands. This also puts it at the end of [`open`], so it is written when nothing changed too.
pub async fn asked(kind: Kind, id: i64, status: &str, case_status: &str) -> Result<()> {
    let sql = format!(
        "UPDATE {} SET status = $2, sf_status = $3, updated_at = now() WHERE id = $1",
        kind.table()
    );
    let query = db::default_connection()?.query(AssertSqlSafe(sql));
    query.bind(id).bind(status).bind(case_status).update().await?;
    Ok(())
}
