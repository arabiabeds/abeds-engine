//! What a customer gets before anything is booked: the hotels and rooms an agent picked, and what each costs.
//!
//! Only the price for the customer is on it. What the agency pays and what it earns stay out, because the paper is made
//! to leave the agency.

use abeds_db::retail_agencies::Agency;
use abeds_db::retail_logos::Logo;
use abeds_db::retail_offers::{Line, Offer};
use abeds_search::offer::Refundability;
use jiff::Timestamp;
use laravel::lang;

use super::paper::{ACCENT, Align, BRAND, INK, MUTED, Paper, WIDTH, Weight};
use crate::offers::{Photos, title_of};
use crate::wording::{adults, board, children, day, joined, moment, no_promise, with_cents};

/// The width of the column with the prices.
const PRICES: f64 = 40.0;
/// The room a photo has.
const PHOTO: (f64, f64) = (40.0, 28.0);

pub(crate) struct OfferPaper<'a> {
    pub offer: &'a Offer,
    pub lines: &'a [Line],
    pub agency: Option<Agency>,
    pub logo: Option<Logo>,
    pub photos: Photos,
    pub made_at: Timestamp,
}

impl OfferPaper<'_> {
    pub fn paper(self) -> Paper {
        let title = title_of(self.offer);
        let mut paper = Paper::new(title.clone());
        self.head(&mut paper, &title);
        paper.rule();
        for (at, line) in self.lines.iter().enumerate() {
            let is_same = |other: &&Line| other.property_id == line.property_id;
            // A hotel stands where its first room does.
            if !self.lines[..at].iter().any(|other| is_same(&other)) {
                let rooms: Vec<&Line> = self.lines[at..].iter().filter(is_same).collect();
                self.hotel(&mut paper, &rooms);
            }
        }
        paper.rule();
        if !self.offer.notes.is_empty() {
            paper.pen(Weight::Bold, 10.0, INK);
            paper.line(6.0, &lang::get!("Notes"), Align::Left);
            paper.pen(Weight::Regular, 9.0, MUTED);
            paper.paragraph(4.5, &self.offer.notes);
            paper.rule();
        }
        paper.pen(Weight::Regular, 8.0, MUTED);
        paper.paragraph(4.2, &no_promise());
        paper
    }

    /// Whose offer it is, and for whom.
    fn head(&self, paper: &mut Paper, title: &str) {
        let has_logo = self.logo.clone().is_some_and(|logo| paper.logo(logo));
        paper.pen(Weight::Bold, 20.0, BRAND);
        paper.cell(WIDTH / 2.0, 10.0, if has_logo { "" } else { "arabiabeds" }, Align::Left);
        paper.pen(Weight::Bold, 14.0, ACCENT);
        paper.cell(WIDTH / 2.0, 10.0, &lang::get!("Quotation"), Align::Right);
        paper.feed(16.0);
        paper.pen(Weight::Bold, 13.0, INK);
        paper.paragraph(7.0, title);

        let Offer {
            agency_name,
            user_name,
            customer_name,
            ..
        } = self.offer;
        let contact = |agency: &Agency| joined(" · ", [&*agency.contact_email, &agency.contact_phone]);
        let contact = self.agency.as_ref().map(contact).unwrap_or_default();
        paper.pen(Weight::Regular, 9.0, MUTED);
        let mut note = |text: &str| paper.paragraph(5.0, text);
        if !customer_name.is_empty() {
            note(&format!("{}: {customer_name}", lang::get!("Prepared for")));
        }
        let agent = joined(" · ", [&**agency_name, user_name]);
        note(&format!("{}: {agent}", lang::get!("Prepared by")));
        if !contact.is_empty() {
            note(&contact);
        }
        let made_on = self.made_at.strftime("%d.%m.%Y");
        note(&format!("{}: {made_on}", lang::get!("Date")));
    }

    /// One hotel with its rooms. What the first one says about the hotel and the stay counts for all.
    fn hotel(&self, paper: &mut Paper, rooms: &[&Line]) {
        let hotel = rooms[0];
        paper.keep_together(50.0);
        let top = paper.mark();
        let photo = self.photos.get(&hotel.image_url);
        let has_photo = photo.is_some_and(|photo| paper.photo(photo, PHOTO));
        if has_photo {
            paper.indent(PHOTO.0 + 4.0);
        }
        let stars = hotel.hotel_stars as usize;
        let name = joined("  ", [&*hotel.hotel_name, &"★".repeat(stars)]);
        paper.pen(Weight::Bold, 13.0, BRAND);
        paper.paragraph(6.5, &name);
        if !hotel.hotel_address.is_empty() {
            paper.pen(Weight::Regular, 9.0, MUTED);
            paper.paragraph(4.8, &hotel.hotel_address);
        }
        paper.pen(Weight::Bold, 9.0, INK);
        paper.paragraph(5.0, &stay_of(hotel));
        if has_photo {
            paper.indent(0.0);
            paper.feed_to(top, PHOTO.1 + 2.0);
        }
        paper.feed(2.0);
        for line in rooms {
            room(paper, line);
        }
        paper.feed(3.0);
    }
}

fn room(paper: &mut Paper, line: &Line) {
    let board = board(&line.board_type).unwrap_or_else(|| joined(" ", [&*line.board_name, &line.board_type]));
    let (name, board) = match &*line.room_name {
        "" => (&*board, ""),
        name => (name, &*board),
    };
    paper.keep_together(20.0);
    let top = paper.mark();
    paper.pen(Weight::Bold, 12.0, BRAND);
    let price = format!("{} {}", with_cents(line.price.customer), line.currency);
    paper.at_the_end(PRICES, 6.0, &price);
    paper.pen(Weight::Bold, 10.0, INK);
    paper.column(WIDTH - PRICES, 5.5, name);
    paper.pen(Weight::Regular, 8.5, MUTED);
    if !board.is_empty() {
        paper.column(WIDTH - PRICES, 4.6, board);
    }
    paper.column(WIDTH - PRICES, 4.6, &cancellation_of(line));
    paper.feed_to(top, 12.0);
    paper.feed(1.5);
}

/// When, how long, and for whom.
fn stay_of(line: &Line) -> String {
    let nights = if line.nights == 1 {
        lang::get!("night")
    } else {
        lang::get!("nights")
    };
    let (from, to) = (day(line.checkin), day(line.checkout));
    let mut stay = format!("{from} – {to} · {} {nights}", line.nights);
    let guests: i64 = line.occupancies.iter().map(|room| room.adults).sum();
    if guests > 0 {
        let mut party = vec![adults(guests)];
        let kids: usize = line.occupancies.iter().map(|room| room.children_ages.len()).sum();
        if kids > 0 {
            party.push(children(kids));
        }
        let rooms = line.occupancies.len();
        if rooms > 1 {
            party.push(format!("{rooms} {}", lang::get!("rooms")));
        }
        stay = format!("{stay} · {}", party.join(", "));
    }
    stay
}

fn cancellation_of(line: &Line) -> String {
    if line.refundability == Refundability::NonRefundable.as_str() {
        return lang::get!("Non-refundable");
    }
    match line.cancel_deadline {
        Some(deadline) => lang::get!("Free cancellation until :until (UTC)", until = moment(deadline)),
        None => lang::get!("Cancellation terms are confirmed at booking"),
    }
}
