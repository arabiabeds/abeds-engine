//! The papers of an agency: what it hands to its customer, and what it owes us.
//!
//! ```text
//! offer       for the customer before anything is booked: what there is, and what it costs
//! voucher     for the guest and the hotel: who stays where and when, and what they have to know
//! proforma    for the agency: what the booking costs it, at its own level of the chain
//! paper       the sheets of all three, and the file they become
//! invoice     the legal document, which our accounting makes elsewhere and an operator uploads
//! ```
//!
//! Each is made anew every time, so it always says what is true now. It is in the language somebody chose, or else in
//! the agency's.
//!
//! No paper says what the supplier takes from us or what the agencies above earn. The terms are the agency's own.

mod offer;
mod paper;
mod proforma;
mod voucher;

use abeds_auth::retail::RetailPrincipal;
use abeds_content::Property;
use abeds_db::bookings::Booking;
use abeds_db::retail_agencies::{self, Agency};
use abeds_db::retail_bookings::RetailBooking;
use abeds_db::retail_logos;
use abeds_db::{Result, retail_invoices};
use abeds_foundation::error::ApiError;
use laravel::lang;

pub(crate) use self::offer::OfferPaper;
pub use self::paper::{Paper, Placed, Sheet, Text};
use self::proforma::Bill;
pub(crate) use self::proforma::own_price;
use self::voucher::Voucher;
use crate::bookings::{has_documents, platform_booking, reach_booking};
use crate::settings::Settings;
use crate::taxes::Taxes;
use crate::wording::{itinerary_of, language_of, spoken_by};
use crate::{RetailService, no_such, refused};

/// A paper that was asked for.
pub struct Document {
    pub filename: String,
    pub language: String,
    pub paper: Paper,
}

/// A file somebody uploaded.
pub struct Upload {
    pub filename: String,
    pub pdf: Vec<u8>,
}

impl Document {
    pub async fn to_pdf(self) -> Result<Vec<u8>> {
        laravel::task::spawn_blocking(move || self.paper.to_pdf(&self.language)).await?
    }
}

impl RetailService {
    /// The voucher of a booking. An empty `language` stands for the agency's. The price is on it only when the agent
    /// wants it, because the customer may not know what the agency asks for the room alone.
    pub async fn voucher(&self, who: &RetailPrincipal, id: i64, language: &str, with_price: bool) -> Result<Document> {
        let booking = reach_booking(who, id).await?;
        if !has_documents(&booking) {
            return Err(too_early("voucher"));
        }
        let agency = agency_of(booking.agency_id).await;
        let language = language_of(language, spoken_by(agency.as_ref()), who.language());
        let platform = platform_booking(&booking).await;
        Ok(self
            .voucher_of(&booking, platform.as_ref(), agency.as_ref(), language, with_price)
            .await)
    }

    /// The voucher of a booking the agency made, with the taxes in the currency of its price.
    pub(crate) async fn voucher_of(
        &self,
        booking: &RetailBooking,
        platform: Option<&Booking>,
        agency: Option<&Agency>,
        language: String,
        with_price: bool,
    ) -> Document {
        let setup = self.search.setup();
        let taxes = platform.and_then(|platform| self.booked_taxes(&setup.tax_labels, booking, platform, 0.0));
        self.voucher_with(booking, platform, taxes.as_ref(), agency, language, with_price)
            .await
    }

    /// Everything but the booking may be missing. A paper without the hotel's telephone number is worth more than none.
    pub(crate) async fn voucher_with(
        &self,
        booking: &RetailBooking,
        platform: Option<&Booking>,
        taxes: Option<&Taxes<'_>>,
        agency: Option<&Agency>,
        language: String,
        with_price: bool,
    ) -> Document {
        let hotel = self.hotel_of(booking).await;
        let logo = logo_of(booking.agency_id).await;
        let voucher = Voucher {
            booking,
            platform,
            agency,
            hotel: hotel.as_ref(),
            taxes,
            with_price,
            made_at: (self.clock)(),
        };
        lang::set_locale(&*language);
        Document {
            filename: format!("voucher-{}.pdf", itinerary_of(booking)),
            paper: voucher.paper(logo, &language),
            language,
        }
    }

    /// What the agency owes for a booking. Whoever may see the booking may have it.
    pub async fn proforma(&self, who: &RetailPrincipal, id: i64, language: &str) -> Result<Document> {
        let booking = reach_booking(who, id).await?;
        if !has_documents(&booking) {
            return Err(too_early("proforma"));
        }
        let agency = agency_of(booking.agency_id).await;
        let language = language_of(language, spoken_by(agency.as_ref()), who.language());
        let settings = Settings::read().await;
        let bill = Bill::of(&booking, settings.proforma_vat_percent);
        let logo = logo_of(booking.agency_id).await;
        lang::set_locale(&*language);
        Ok(Document {
            filename: format!("{}.pdf", proforma::number(&booking)),
            paper: bill.paper(&booking, logo, (self.clock)()),
            language,
        })
    }

    /// The invoice an operator uploaded for a booking.
    pub async fn invoice(&self, who: &RetailPrincipal, id: i64) -> Result<Upload> {
        let booking = reach_booking(who, id).await?;
        let file = retail_invoices::file_of(booking.id).await?;
        let (filename, pdf) = file.ok_or_else(|| no_such("invoice"))?;
        Ok(Upload { filename, pdf })
    }

    async fn hotel_of(&self, booking: &RetailBooking) -> Option<Property> {
        let id = &booking.property_id;
        let hotel = abeds_content::property(id, &self.search.amenities(), None).await;
        let unread = |error: &ApiError| tracing::warn!(%error, id, "a voucher is made without its hotel's address");
        hotel.inspect_err(unread).ok()
    }
}

/// An agency without its details when they cannot be read.
pub(crate) async fn agency_of(id: i64) -> Option<Agency> {
    let agency = retail_agencies::find_below(id, id).await;
    agency.unwrap_or_else(|error| {
        tracing::error!(%error, id, "something is written without the agency's own details");
        None
    })
}

/// The logo of the agency, or of the nearest one above it that has one.
pub(crate) async fn logo_of(id: i64) -> Option<retail_logos::Logo> {
    let logo = retail_logos::nearest(id).await;
    logo.unwrap_or_else(|error| {
        tracing::error!(%error, id, "a paper is made without the agency's logo");
        None
    })
}

fn too_early(paper: &str) -> laravel::Error {
    refused(ApiError::conflict(format!(
        "a {paper} exists only for a booking the supplier accepted"
    )))
}

/// The first line of every paper: whose it is on the left, and what it is on the right.
fn letterhead(paper: &mut Paper, logo: Option<retail_logos::Logo>, title: &str, size: f64, below_logo: f64) {
    use self::paper::{ACCENT, Align, BRAND, WIDTH, Weight};

    if logo.is_some_and(|logo| paper.logo(logo)) {
        paper.pen(Weight::Bold, size, ACCENT);
        paper.line(12.0, title, Align::Right);
        paper.feed(below_logo);
        return;
    }
    paper.pen(Weight::Bold, 20.0, BRAND);
    paper.cell(WIDTH / 2.0, 10.0, "arabiabeds", Align::Left);
    paper.pen(Weight::Bold, size, ACCENT);
    paper.cell(WIDTH / 2.0, 10.0, title, Align::Right);
    paper.feed(10.0);
}

fn status(booking: &RetailBooking) -> String {
    match &*booking.status {
        "confirmed" => lang::get!("Confirmed"),
        "on_request" => lang::get!("On request -- awaiting the hotel's confirmation"),
        "cancelled" => lang::get!("Cancelled"),
        "cancelling" => lang::get!("Being cancelled"),
        "cancel_review" => lang::get!("Cancellation under review"),
        other => other.to_owned(),
    }
}
