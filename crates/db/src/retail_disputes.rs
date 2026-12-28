//! `own_portal.retail_disputes` with their comments and files: what an agency complains about, one booking at a time.
//!
//! The columns that begin with `sf_` belong to the Case our staff works with: see [`crate::retail_cases`].

use jiff::Timestamp;
use jiff::civil::Date;
use laravel::Result;
use laravel::db::{self, AssertSqlSafe};
use serde::Serialize;

use crate::Money;
use crate::retail_agencies::Reach;
use crate::retail_bookings::size_of_page;

/// A dispute as it is stored. What is not serialized is for nobody at the agency.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Dispute {
    pub id: i64,
    pub booking_id: i64,
    pub itinerary_id: Option<String>,
    pub hotel_name: String,
    pub checkin: Date,
    pub checkout: Date,
    /// The one that booked, whoever raised it.
    pub agency_id: i64,
    pub agency_name: String,
    pub user_id: i64,
    pub user_name: String,
    pub category: String,
    /// Who complains: `hotel` or `agency_customer`.
    pub complaint_source: String,
    pub description: String,
    pub requested_resolution: String,
    pub requested_amount: Option<f64>,
    /// That of the booking.
    pub currency: String,
    pub status: String,
    /// `pending` until there is a Case, and `synced` from then on.
    pub sf_sync_status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sf_case_number: Option<String>,
    #[serde(skip)]
    pub sf_case_id: Option<String>,
    #[serde(skip)]
    pub sf_status: Option<String>,
    /// How often we tried to open the Case.
    #[serde(skip)]
    pub sf_attempts: i32,
    #[serde(skip)]
    pub sf_last_error: Option<String>,
    #[serde(skip)]
    pub sf_synced_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Comment {
    pub id: i64,
    pub dispute_id: i64,
    pub author: String,
    pub body: String,
    /// Our staff wrote it in the Case.
    pub from_operations: bool,
    pub created_at: Timestamp,
}

/// A file without its contents.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Attachment {
    pub id: i64,
    pub dispute_id: i64,
    pub filename: String,
    pub content_type: String,
    #[db(rename = "size_bytes")]
    pub size: i32,
    pub created_at: Timestamp,
}

#[derive(Clone, Debug, db::FromRow)]
pub struct File {
    pub filename: String,
    /// `image/jpeg`, `image/png` or `application/pdf`.
    pub content_type: String,
    pub data: Vec<u8>,
}

/// Which disputes a list has. Those of everybody within reach, as far as nothing else is said.
#[derive(Clone, Debug)]
pub struct Filter {
    /// By the booking: a dispute belongs to who may see that.
    pub reach: Reach,
    pub agency_id: Option<i64>,
    pub booking_id: Option<i64>,
    /// Empty for every one.
    pub status: String,
}

// Macros, because `concat!` takes literals only.
macro_rules! select_disputes {
    () => {
        "SELECT d.id, d.booking_id, b.itinerary_id, b.hotel_name, b.checkin, b.checkout, d.agency_id,
             a.name AS agency_name, d.user_id, u.full_name AS user_name, d.category, d.complaint_source, d.description,
             d.requested_resolution, d.requested_amount::float8 AS requested_amount, d.currency, d.status,
             d.sf_sync_status, d.sf_case_number, d.sf_case_id, d.sf_status, d.sf_attempts, d.sf_last_error,
             d.sf_synced_at, d.created_at, d.updated_at "
    };
}

macro_rules! from_disputes {
    () => {
        "FROM own_portal.retail_disputes d
         JOIN own_portal.retail_bookings b ON b.id = d.booking_id
         JOIN own_portal.retail_agencies a ON a.id = d.agency_id
         JOIN own_portal.retail_users u ON u.id = d.user_id "
    };
}

/// `$1` and `$2` are those of a [`Reach`].
macro_rules! within_reach {
    () => {
        "WHERE d.agency_id IN (SELECT descendant_id FROM own_portal.retail_agency_closure WHERE ancestor_id = $1)
             AND ($2::bigint IS NULL OR b.user_id = $2) "
    };
}

macro_rules! chosen {
    () => {
        concat!(
            from_disputes!(),
            within_reach!(),
            "AND ($3::bigint IS NULL OR d.agency_id = $3) AND ($4::bigint IS NULL OR d.booking_id = $4)
             AND ($5::text = '' OR d.status = $5) "
        )
    };
}

pub async fn find(id: i64) -> Result<Option<Dispute>> {
    db::default_connection()?
        .query(concat!(select_disputes!(), from_disputes!(), "WHERE d.id = $1"))
        .bind(id)
        .select_one_as()
        .await
}

pub async fn find_within(reach: Reach, id: i64) -> Result<Option<Dispute>> {
    db::default_connection()?
        .query(concat!(
            select_disputes!(),
            from_disputes!(),
            within_reach!(),
            "AND d.id = $3"
        ))
        .bind(reach.above)
        .bind(reach.user_id)
        .bind(id)
        .select_one_as()
        .await
}

/// One page, the newest first, and how many there are.
pub async fn page(filter: &Filter, limit: i64, offset: i64) -> Result<(i64, Vec<Dispute>)> {
    let Filter {
        reach,
        agency_id,
        booking_id,
        status,
    } = filter;
    let total = db::default_connection()?
        .query(concat!("SELECT count(*) ", chosen!()))
        .bind(reach.above)
        .bind(reach.user_id)
        .bind(agency_id)
        .bind(booking_id)
        .bind(status)
        .scalar::<i64>()
        .await?;
    let disputes = db::default_connection()?
        .query(concat!(
            select_disputes!(),
            chosen!(),
            "ORDER BY d.created_at DESC, d.id DESC LIMIT $6 OFFSET $7"
        ))
        .bind(reach.above)
        .bind(reach.user_id)
        .bind(agency_id)
        .bind(booking_id)
        .bind(status)
        .bind(size_of_page(limit))
        .bind(offset.max(0))
        .select_as()
        .await?;
    Ok((total.unwrap_or_default(), disputes))
}

/// One page of the disputes of an organization, the newest first, and how many there are. An empty status leaves it
/// open.
pub async fn page_for_staff(
    organization_id: i64,
    status: &str,
    limit: i64,
    offset: i64,
) -> Result<(i64, Vec<Dispute>)> {
    const CHOSEN: &str = concat!(
        from_disputes!(),
        "WHERE a.organization_id = $1 AND ($2::text = '' OR d.status = $2) "
    );
    let total = db::default_connection()?
        .query(AssertSqlSafe(format!("SELECT count(*) {CHOSEN}")))
        .bind(organization_id)
        .bind(status)
        .scalar::<i64>()
        .await?;
    let page = format!(
        "{}{CHOSEN}ORDER BY d.created_at DESC, d.id DESC LIMIT $3 OFFSET $4",
        select_disputes!()
    );
    let disputes = db::default_connection()?
        .query(AssertSqlSafe(page))
        .bind(organization_id)
        .bind(status)
        .bind(size_of_page(limit))
        .bind(offset.max(0))
        .select_as()
        .await?;
    Ok((total.unwrap_or_default(), disputes))
}

/// The fields are those of [`Dispute`].
#[derive(Clone, Debug)]
pub struct NewDispute<'a> {
    pub booking_id: i64,
    pub agency_id: i64,
    pub user_id: i64,
    pub category: &'a str,
    pub complaint_source: &'a str,
    pub description: &'a str,
    pub requested_resolution: &'a str,
    pub requested_amount: Option<f64>,
    pub currency: &'a str,
}

/// What became of a new dispute, with its id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Raised {
    New(i64),
    /// This one is open already, about the same booking and for the same reason.
    Before(i64),
}

pub async fn raise(dispute: &NewDispute<'_>) -> Result<Raised> {
    let NewDispute {
        booking_id,
        agency_id,
        user_id,
        category,
        complaint_source,
        description,
        requested_resolution,
        requested_amount,
        currency,
    } = *dispute;
    let amount = requested_amount.map(Money);
    db::transaction(async |tx| {
        // Of two people who complain at the same moment the second one finds the first.
        db::query!(
            tx,
            "SELECT id FROM own_portal.retail_bookings WHERE id = {booking_id} FOR NO KEY UPDATE"
        )
        .scalar::<i64>()
        .await?;
        let before = db::query!(
            tx,
            "SELECT id FROM own_portal.retail_disputes
             WHERE booking_id = {booking_id} AND category = {category} AND status NOT IN ('resolved', 'rejected')
             ORDER BY created_at DESC, id DESC LIMIT 1"
        );
        if let Some(id) = before.scalar::<i64>().await? {
            return Ok(Raised::Before(id));
        }
        let id = db::query!(
            tx,
            "INSERT INTO own_portal.retail_disputes
                 (booking_id, agency_id, user_id, category, complaint_source, description, requested_resolution,
                  requested_amount, currency)
             VALUES ({booking_id}, {agency_id}, {user_id}, {category}, {complaint_source}, {description},
                 {requested_resolution}, {amount}::numeric, {currency}) RETURNING id"
        );
        let id = id.insert_returning_id().await?;
        id.map(Raised::New)
            .ok_or_else(|| laravel::Error::msg("a new dispute has no id"))
    })
    .await
}

/// The conversation, the oldest comment first.
pub async fn comments(id: i64) -> Result<Vec<Comment>> {
    db::query!(
        "SELECT id, dispute_id, author, body, from_operations, created_at
         FROM own_portal.retail_dispute_messages WHERE dispute_id = {id} ORDER BY id LIMIT 200"
    )
    .select_as()
    .await
}

/// Adds what somebody of the agency says. `false` when the dispute is closed.
pub async fn comment(id: i64, user_id: i64, author: &str, body: &str) -> Result<bool> {
    let added = db::query!(
        "WITH dispute AS (
             UPDATE own_portal.retail_disputes SET updated_at = now()
             WHERE id = {id} AND status NOT IN ('resolved', 'rejected') RETURNING id)
         INSERT INTO own_portal.retail_dispute_messages (dispute_id, user_id, author, body)
         SELECT id, {user_id}, {author}, {body} FROM dispute"
    );
    Ok(added.insert().await?.rows_affected() > 0)
}

pub async fn attachments(id: i64) -> Result<Vec<Attachment>> {
    db::query!(
        "SELECT id, dispute_id, filename, content_type, size_bytes, created_at
         FROM own_portal.retail_dispute_attachments WHERE dispute_id = {id} ORDER BY id LIMIT 20"
    )
    .select_as()
    .await
}

pub async fn file(id: i64, file_id: i64) -> Result<Option<File>> {
    db::query!(
        "SELECT filename, content_type, data FROM own_portal.retail_dispute_attachments
         WHERE dispute_id = {id} AND id = {file_id}"
    )
    .select_one_as()
    .await
}

/// What became of a new file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attached {
    Yes,
    /// The dispute is closed.
    Closed,
    /// It has as many files as it can hold.
    Full,
}

pub async fn attach(id: i64, file: &File, most: i64) -> Result<Attached> {
    let File {
        filename,
        content_type,
        data,
    } = file;
    let size = data.len() as i64;
    db::transaction(async |tx| {
        // Two files at the same moment are counted one after the other.
        let is_open = db::query!(
            tx,
            "SELECT status NOT IN ('resolved', 'rejected') FROM own_portal.retail_disputes
             WHERE id = {id} FOR NO KEY UPDATE"
        );
        if is_open.scalar::<bool>().await? != Some(true) {
            return Ok(Attached::Closed);
        }
        let held = db::query!(
            tx,
            "SELECT count(*) FROM own_portal.retail_dispute_attachments WHERE dispute_id = {id}"
        );
        if held.scalar::<i64>().await?.unwrap_or_default() >= most {
            return Ok(Attached::Full);
        }
        db::query!(
            tx,
            "INSERT INTO own_portal.retail_dispute_attachments (dispute_id, filename, content_type, size_bytes, data)
             VALUES ({id}, {filename}, {content_type}, {size}::int, {data})"
        )
        .insert()
        .await?;
        db::query!(
            tx,
            "UPDATE own_portal.retail_disputes SET updated_at = now() WHERE id = {id}"
        )
        .update()
        .await?;
        Ok(Attached::Yes)
    })
    .await
}
