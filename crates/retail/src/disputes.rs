//! Disputes: what an agency complains about to us, one booking at a time.
//!
//! The agency says what is wrong and what it wants, and adds comments and files for as long as the dispute is open.
//! Our staff answers in a Case and never here, so the status only changes there.
//!
//! Who may see a booking may see its disputes. Raising one and adding to it takes [`Permission::Dispute`].

use std::io::Cursor;

use abeds_auth::retail::{Permission, RetailPrincipal};
use abeds_db::Result;
use abeds_db::retail_bookings::{FAILED, PENDING};
use abeds_db::retail_disputes::{self, Attached, Attachment, Comment, Dispute, File, Filter, NewDispute, Raised};
use abeds_foundation::error::ApiError;
use abeds_search::round2;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use image::{ImageFormat, ImageReader};
use jiff::Timestamp;
use serde::{Deserialize, Deserializer, Serialize};

use crate::bookings::reach_booking;
use crate::cases::{NewCase, is_open, next_step};
use crate::input::{invalid, written};
use crate::{OperatorDesk, RetailService, no_such, reach, reach_of, refused, require};

/// With what our staff calls each of them.
const CATEGORIES: [(&str, &str); 5] = [
    ("not_as_booked", "Room / hotel not as booked"),
    ("overbooking_walk", "Overbooking / walk"),
    ("wrong_price", "Wrong price / charge"),
    ("cancellation_noshow_charge", "Cancellation / no-show charge"),
    ("other", "Other"),
];
const MAX_AMOUNT: f64 = 10_000_000.0;
const MAX_FILES: i64 = 5;
const MAX_FILE: usize = 5 << 20;
/// In letters, without the ending. The table takes 200.
const MAX_FILENAME: usize = 120;

#[derive(Debug, Serialize)]
pub struct DisputePage {
    /// What the agency calls it when it talks to us: `DSP-000123`.
    pub reference: String,
    #[serde(flatten)]
    pub dispute: Dispute,
    /// How often we tried to open its Case is nothing for an agency, so it always says 0.
    pub sf_attempts: i32,
    pub next_step: &'static str,
    pub is_open: bool,
    /// Whether the user can still add comments and files.
    pub can_add: bool,
    /// Neither these nor the files are in a list.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub messages: Vec<Comment>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
}

/// Which disputes are asked for. Zero and an empty status ask for all.
#[derive(Clone, Debug, Default)]
pub struct WantedDisputes {
    pub booking_id: i64,
    pub agency_id: i64,
    pub status: String,
}

/// A new dispute, as the agency fills it in.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Complaint {
    pub booking_id: i64,
    pub category: String,
    /// Who complains: `hotel` or `agency_customer`.
    pub complaint_source: String,
    pub description: String,
    pub requested_resolution: String,
    /// In the currency of the booking.
    pub requested_amount: Option<f64>,
}

/// A file that proves something.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct NewEvidence {
    pub filename: String,
    #[serde(deserialize_with = "from_base64")]
    pub data: Vec<u8>,
}

impl RetailService {
    /// One page of the disputes `who` can see, the newest first, and how many there are.
    pub async fn disputes(
        &self,
        who: &RetailPrincipal,
        wanted: WantedDisputes,
        limit: i64,
        offset: i64,
    ) -> Result<(i64, Vec<DisputePage>)> {
        let WantedDisputes {
            booking_id,
            agency_id,
            status,
        } = wanted;
        if agency_id > 0 {
            reach(who, agency_id).await?;
        }
        let filter = Filter {
            reach: reach_of(who),
            agency_id: (agency_id > 0).then_some(agency_id),
            booking_id: (booking_id > 0).then_some(booking_id),
            status,
        };
        let (total, disputes) = retail_disputes::page(&filter, limit, offset).await?;
        let pages = disputes.into_iter().map(|dispute| page_of(who, dispute));
        Ok((total, pages.collect()))
    }

    /// One dispute with all that was said and sent.
    pub async fn dispute(&self, who: &RetailPrincipal, id: i64) -> Result<DisputePage> {
        let dispute = reach_dispute(who, id).await?;
        Ok(DisputePage {
            messages: retail_disputes::comments(id).await?,
            attachments: retail_disputes::attachments(id).await?,
            ..page_of(who, dispute)
        })
    }

    /// Raises a dispute about a booking `who` can see, whoever made it. There is one open dispute of a kind about a
    /// booking: more about the same is a comment.
    pub async fn raise_dispute(&self, who: &RetailPrincipal, complaint: Complaint) -> Result<DisputePage> {
        require(who, Permission::Dispute)?;
        let complaint = complaint.checked()?;
        let booking = reach_booking(who, complaint.booking_id).await?;
        if matches!(&*booking.status, PENDING | FAILED) {
            return Err(conflict("a dispute can only be raised on a booking that was made"));
        }
        let dispute = NewDispute {
            booking_id: booking.id,
            agency_id: booking.agency_id,
            user_id: who.user.id,
            category: &complaint.category,
            complaint_source: &complaint.complaint_source,
            description: &complaint.description,
            requested_resolution: &complaint.requested_resolution,
            requested_amount: complaint.requested_amount,
            currency: &booking.currency,
        };
        match retail_disputes::raise(&dispute).await? {
            Raised::New(id) => self.dispute(who, id).await,
            Raised::Before(id) => Err(conflict(format!(
                "this booking already has an open dispute in this category; add a comment to {}",
                reference(id)
            ))),
        }
    }

    pub async fn comment_on_dispute(&self, who: &RetailPrincipal, id: i64, body: &str) -> Result<DisputePage> {
        require(who, Permission::Dispute)?;
        let body = written("body", body, 1..=5000, "write 1 to 5000 characters")?;
        reach_dispute(who, id).await?;
        if !retail_disputes::comment(id, who.user.id, &who.user.full_name, &body).await? {
            return Err(closed());
        }
        self.dispute(who, id).await
    }

    pub async fn add_evidence(&self, who: &RetailPrincipal, id: i64, evidence: NewEvidence) -> Result<DisputePage> {
        require(who, Permission::Dispute)?;
        let file = evidence.checked().map_err(|reason| invalid("data", reason))?;
        reach_dispute(who, id).await?;
        match retail_disputes::attach(id, &file, MAX_FILES).await? {
            Attached::Yes => self.dispute(who, id).await,
            Attached::Closed => Err(closed()),
            Attached::Full => Err(conflict(format!("a dispute takes at most {MAX_FILES} files"))),
        }
    }

    pub async fn evidence(&self, who: &RetailPrincipal, id: i64, file_id: i64) -> Result<File> {
        reach_dispute(who, id).await?;
        let file = retail_disputes::file(id, file_id).await?;
        file.ok_or_else(|| no_such("file"))
    }
}

impl Complaint {
    fn checked(self) -> Result<Self> {
        if self.booking_id <= 0 {
            return Err(invalid("booking_id", "booking_id is required"));
        }
        if category_name(&self.category).is_none() {
            let categories = CATEGORIES.map(|(category, _)| category).join(", ");
            return Err(invalid("category", format!("category must be one of {categories}")));
        }
        if !matches!(&*self.complaint_source, "hotel" | "agency_customer") {
            let message = "complaint_source must be hotel or agency_customer";
            return Err(invalid("complaint_source", message));
        }
        let description = written(
            "description",
            &self.description,
            10..=5000,
            "describe the problem in 10 to 5000 characters",
        )?;
        let requested_resolution = written(
            "requested_resolution",
            &self.requested_resolution,
            0..=1000,
            "the requested resolution is limited to 1000 characters",
        )?;
        let requested_amount = self.requested_amount.map(round2);
        if requested_amount.is_some_and(|amount| !(0.01..=MAX_AMOUNT).contains(&amount)) {
            let message = "requested_amount must be a positive amount";
            return Err(invalid("requested_amount", message));
        }
        Ok(Self {
            description,
            requested_resolution,
            requested_amount,
            ..self
        })
    }
}

impl NewEvidence {
    /// The first bytes say what the file is, and never its name: our staff opens it.
    fn checked(self) -> std::result::Result<File, &'static str> {
        let Self { filename, data } = self;
        if data.is_empty() {
            return Err("the file is empty");
        }
        if data.len() > MAX_FILE {
            return Err("the file is larger than 5 MB");
        }
        let (content_type, ending) = if data.starts_with(b"%PDF-") {
            ("application/pdf", "pdf")
        } else {
            let (format, content_type, ending) = match image::guess_format(&data) {
                Ok(format @ ImageFormat::Png) => (format, "image/png", "png"),
                Ok(format @ ImageFormat::Jpeg) => (format, "image/jpeg", "jpg"),
                _ => return Err("the file must be a JPEG, PNG or PDF"),
            };
            let image = ImageReader::with_format(Cursor::new(&data), format);
            image.into_dimensions().map_err(|_| "the image is not readable")?;
            (content_type, ending)
        };
        Ok(File {
            filename: clean(&filename, ending),
            content_type: content_type.to_owned(),
            data,
        })
    }
}

/// The name of a file without its folders and without what a system does not allow in one, with the ending of what the
/// file really is.
fn clean(filename: &str, ending: &str) -> String {
    let filename = filename.trim().trim_end_matches(['/', '\\']);
    let filename = filename.rsplit(['/', '\\']).next().unwrap_or_default();
    let filename = filename.replace(
        |letter: char| letter.is_ascii_control() || r#"<>:"|?*"#.contains(letter),
        "_",
    );
    let filename = filename.trim_matches(['.', ' ']);
    let stem = filename.rsplit_once('.').map_or(filename, |(stem, _)| stem);
    let stem: String = stem.chars().take(MAX_FILENAME).collect();
    let stem = if stem.is_empty() { "evidence" } else { &stem };
    format!("{stem}.{ending}")
}

fn from_base64<'de, D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Vec<u8>, D::Error> {
    let data = String::deserialize(deserializer)?;
    let data = STANDARD.decode(data.replace(['\r', '\n'], ""));
    data.map_err(|_| serde::de::Error::custom("data must be the file, base64 encoded"))
}

fn page_of(who: &RetailPrincipal, dispute: Dispute) -> DisputePage {
    let is_open = is_open(&dispute.status);
    DisputePage {
        reference: reference(dispute.id),
        next_step: next_step(&dispute.status),
        is_open,
        can_add: is_open && who.can(Permission::Dispute),
        dispute,
        sf_attempts: 0,
        messages: vec![],
        attachments: vec![],
    }
}

/// The disputes as our own staff sees them.
impl OperatorDesk<'_> {
    /// One page, the newest first, and how many there are. An empty status asks for all.
    pub async fn disputes(&self, status: &str, limit: i64, offset: i64) -> Result<(i64, Vec<FollowedDispute>)> {
        let organization_id = self.operator.organization_id;
        let (total, disputes) = retail_disputes::page_for_staff(organization_id, status, limit, offset).await?;
        let followed = |mut dispute: Dispute| FollowedDispute {
            reference: reference(dispute.id),
            case_url: dispute.sf_case_id.as_deref().and_then(|id| self.retail.case_page(id)),
            sf_case_id: dispute.sf_case_id.take(),
            sf_status: dispute.sf_status.take(),
            sf_attempts: dispute.sf_attempts,
            sf_last_error: dispute.sf_last_error.take(),
            sf_synced_at: dispute.sf_synced_at,
            dispute,
        };
        Ok((total, disputes.into_iter().map(followed).collect()))
    }
}

/// A dispute and how its Case is doing.
#[derive(Debug, Serialize)]
pub struct FollowedDispute {
    #[serde(flatten)]
    pub dispute: Dispute,
    pub reference: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sf_case_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sf_status: Option<String>,
    /// How often we tried to open the Case.
    pub sf_attempts: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sf_last_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sf_synced_at: Option<Timestamp>,
    /// Where our staff opens the Case.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub case_url: Option<String>,
}

fn category_name(category: &str) -> Option<&'static str> {
    let mut categories = CATEGORIES.iter();
    categories.find(|(name, _)| *name == category).map(|(_, name)| *name)
}

/// A dispute as our staff gets it.
pub(crate) fn case_of(dispute: Dispute) -> NewCase {
    let reference = reference(dispute.id);
    let category = category_name(&dispute.category).unwrap_or_default();
    let source = if dispute.complaint_source == "hotel" {
        "Hotel"
    } else {
        "Agency's customer"
    };
    let amount = dispute.requested_amount;
    let amount = amount.map_or_else(|| "-".to_owned(), |amount| format!("{amount:.2} {}", dispute.currency));
    let resolution = Some(&*dispute.requested_resolution).filter(|text| !text.is_empty());
    let itinerary = dispute.itinerary_id.as_deref();
    let description = [
        format!("Retail dispute {reference}"),
        format!("Category: {category}"),
        format!("Complaint source: {source}"),
        format!("Agency: {} (retail agency #{})", dispute.agency_name, dispute.agency_id),
        format!("Raised by: {}", dispute.user_name),
        format!(
            "Booking: {} (retail booking #{})",
            itinerary.unwrap_or("-"),
            dispute.booking_id
        ),
        format!("Hotel: {}", dispute.hotel_name),
        format!("Stay: {} to {}", dispute.checkin, dispute.checkout),
        format!("Requested amount: {amount}"),
        format!("Requested resolution: {}", resolution.unwrap_or("-")),
        String::new(),
        "Description:".to_owned(),
        dispute.description,
    ];
    let mut title = format!("{category} - {}", dispute.hotel_name);
    if let Some(itinerary_id) = itinerary {
        title.extend([" ", itinerary_id]);
    }
    NewCase {
        token: format!("[Retail dispute {reference}]"),
        title,
        description: description.join("\n"),
        itinerary_id: dispute.itinerary_id,
    }
}

/// What an agency calls a dispute when it talks to us.
fn reference(id: i64) -> String {
    format!("DSP-{id:06}")
}

async fn reach_dispute(who: &RetailPrincipal, id: i64) -> Result<Dispute> {
    let dispute = retail_disputes::find_within(reach_of(who), id).await?;
    dispute.ok_or_else(|| no_such("dispute"))
}

fn conflict(message: impl Into<String>) -> abeds_db::Error {
    refused(ApiError::conflict(message))
}

fn closed() -> abeds_db::Error {
    conflict("this dispute is closed")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_keeps_what_is_safe_of_its_name() {
        for (filename, kept) in [
            ("photo.jpeg", "photo.pdf"),
            (r"C:\Users\guest\oda fotoğrafı.PNG", "oda fotoğrafı.pdf"),
            ("../../etc/passwd", "passwd.pdf"),
            ("a\"b\r\nc.pdf", "a_b__c.pdf"),
            (" .hidden. ", "hidden.pdf"),
            ("", "evidence.pdf"),
            ("/", "evidence.pdf"),
        ] {
            assert_eq!(clean(filename, "pdf"), kept, "{filename:?}");
        }
        assert_eq!(clean(&"ş".repeat(300), "pdf").chars().count(), MAX_FILENAME + 4);
    }
}
