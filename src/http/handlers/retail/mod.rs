//! The retail site on its own host: its API, `/retail/v1/**`, and its pages. The rules are in `abeds_retail`.

pub mod agencies;
pub mod api_booking_cancellation;
pub mod api_booking_change;
pub mod api_booking_change_requests;
pub mod api_booking_summary;
pub mod api_booking_voucher;
pub mod api_bookings;
pub mod booking_cancellation;
pub mod booking_change;
pub mod booking_export;
pub mod booking_guest;
pub mod booking_invoice;
pub mod booking_notifications;
pub mod booking_proforma;
pub mod booking_voucher;
pub mod booking_voucher_share;
pub mod bookings;
pub mod card_payments;
pub mod commissions;
pub mod credit;
pub mod destinations;
pub mod dispute_comments;
pub mod dispute_files;
pub mod disputes;
pub mod hotel_rooms;
pub mod hotels;
pub mod ledger;
pub mod ledger_export;
pub mod logo;
pub mod me;
pub mod my_password;
pub mod offer_hotels;
pub mod offer_letters;
pub mod offer_lines;
pub mod offer_pdf;
pub mod offers;
pub mod pages;
pub mod payment_booking;
pub mod payment_cards;
pub mod payment_notices;
pub mod payment_options;
pub mod quotes;
pub mod report;
pub mod report_export;
pub mod search_events;
pub mod searches;
pub mod session;
pub mod sign_in_page;
pub mod support_config;
pub mod support_conversations;
pub mod support_messages;
pub mod support_ticket_comments;
pub mod support_tickets;
pub mod user_password;
pub mod users;

use abeds_retail::Export;
use laravel::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE};
use laravel::prelude::*;

/// The search a hotel's page was opened from. The page works without one too.
#[laravel::query]
pub struct OpenedFrom {
    #[default]
    pub sid: String,
}

/// Which part of a long list is asked for. Zero, or anything that is no number, leaves it to the list.
#[laravel::query]
pub struct Page {
    #[default]
    pub limit: i64,
    #[default]
    pub offset: i64,
}

/// How a paper is wanted. An empty language stands for the agency's.
#[laravel::query]
pub struct Paper {
    #[default]
    pub lang: String,
    /// `1` puts the price on a voucher.
    #[default]
    pub price: String,
    /// `1` saves the file, and anything else shows it.
    #[default]
    pub download: String,
}

/// How a file for a spreadsheet is wanted: `csv` or `xlsx`, in `en`, `tr` or the user's own language.
#[laravel::query]
pub struct Sheet {
    #[default]
    pub format: String,
    #[default]
    pub lang: String,
}

/// A file to save. It names guests and what they paid, so nobody on the way may keep it.
fn file(export: Export) -> Response {
    let headers = [
        (CONTENT_TYPE, export.content_type.to_owned()),
        (
            CONTENT_DISPOSITION,
            format!("attachment; filename=\"{}\"", export.filename),
        ),
        (CACHE_CONTROL, "private, no-store".to_owned()),
    ];
    (headers, export.contents).into_response()
}

/// A PDF for the browser. It names a guest, so nobody on the way may keep it.
pub(super) fn pdf(filename: &str, wanted: &Paper, file: Vec<u8>) -> Response {
    let how = if wanted.download == "1" { "attachment" } else { "inline" };
    // The name of an uploaded file could end the header early.
    let is_safe = |letter: char| letter.is_ascii_graphic() && !matches!(letter, '"' | '\\');
    let name: String = filename
        .chars()
        .map(|letter| if is_safe(letter) { letter } else { '_' })
        .collect();
    let headers = [
        (CONTENT_TYPE, "application/pdf".to_owned()),
        (CONTENT_DISPOSITION, format!("{how}; filename=\"{name}\"")),
        (CACHE_CONTROL, "private, no-store".to_owned()),
    ];
    (headers, file).into_response()
}
