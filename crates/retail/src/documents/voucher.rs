//! What the guest shows at the hotel.
//!
//! The hotel's own confirmation number, its remarks, its check-in instructions and what has to be paid there are always
//! on it: some suppliers demand that, and the guest finds out too late otherwise. What the customer paid is on it only
//! when the agency wants that.
//!
//! When some rooms were cancelled, it is about the rooms that are left. A booking that was cancelled whole still lists
//! them all.

use std::collections::BTreeMap;

use abeds_content::Property;
use abeds_db::bookings::Booking;
use abeds_db::retail_agencies::Agency;
use abeds_db::retail_bookings::{CANCELLED, RetailBooking, Room};
use abeds_db::retail_logos::Logo;
use abeds_search::offer::Refundability;
use jiff::Timestamp;
use laravel::lang;

use super::paper::{Align, INK, MUTED, Paper, WIDTH, Weight};
use super::{letterhead, status};
use crate::search::HotelPolicies;
use crate::taxes::Taxes;
use crate::wording::{
    adults, at_the_hotel, day, every_room, guest_of, itinerary_of, joined, legal_notice, meals, moment, named,
    only_bed, what_is_left, whole, with_cents,
};

pub(super) struct Voucher<'a> {
    pub booking: &'a RetailBooking,
    pub platform: Option<&'a Booking>,
    /// Whose telephone number the guest gets. Never that of an agency above it: the guest has never heard of it.
    pub agency: Option<&'a Agency>,
    pub hotel: Option<&'a Property>,
    pub taxes: Option<&'a Taxes<'a>>,
    pub with_price: bool,
    pub made_at: Timestamp,
}

impl Voucher<'_> {
    pub fn paper(&self, logo: Option<Logo>, language: &str) -> Paper {
        let title = lang::get!("Hotel voucher");
        let booking = what_is_left(self.booking);
        let booking = &*booking;
        let mut paper = Paper::new(format!("{title} {}", itinerary_of(booking)));
        letterhead(&mut paper, logo, &title, 14.0, 4.0);
        self.issuer(&mut paper);
        paper.rule();
        self.reference(&mut paper);
        paper.rule();
        self.hotel(&mut paper);
        paper.rule();
        self.stay(&mut paper, booking);
        paper.rule();
        paper.field(&lang::get!("Cancellation"), &cancellation(booking));
        if self.with_price {
            self.price(&mut paper, booking, language);
        }
        self.payable_at_the_hotel(&mut paper, language);
        self.remarks(&mut paper);
        self.instructions(&mut paper);
        self.fees_and_policies(&mut paper);
        paper.rule();
        self.footer(&mut paper);
        paper
    }

    fn issuer(&self, paper: &mut Paper) {
        paper.pen(Weight::Regular, 9.0, MUTED);
        let issuer = format!("{}: {}", lang::get!("Issued by"), self.booking.agency_name);
        paper.line(5.0, &issuer, Align::Left);
        let contact = self
            .agency
            .map(|agency| [&*agency.contact_email, &agency.contact_phone]);
        let contact = joined(" · ", contact.into_iter().flatten());
        if !contact.is_empty() {
            paper.pen(Weight::Regular, 9.0, INK);
            let support = format!("{}: {contact}", lang::get!("Customer support"));
            paper.line(5.0, &support, Align::Left);
        }
    }

    fn reference(&self, paper: &mut Paper) {
        paper.field(&lang::get!("Booking reference"), itinerary_of(self.booking));
        let number = self.platform.map(|platform| platform.hotel_confirmation_number.trim());
        let number = number.filter(|number| !number.is_empty()).map(str::to_owned);
        let number = number.unwrap_or_else(|| lang::get!("to be confirmed by the hotel"));
        paper.field(&lang::get!("Hotel confirmation"), &number);
        paper.field(&lang::get!("Status"), &status(self.booking));
    }

    fn hotel(&self, paper: &mut Paper) {
        paper.field(&lang::get!("Hotel"), &self.booking.hotel_name);
        let Some(Property { summary, .. }) = self.hotel else {
            return;
        };
        let address = joined(", ", [&*summary.address, &summary.city, &summary.country_code]);
        if !address.is_empty() {
            paper.field(&lang::get!("Address"), &address);
        }
        if !summary.phone.is_empty() {
            paper.field(&lang::get!("Phone"), &summary.phone);
        }
    }

    fn stay(&self, paper: &mut Paper, booking: &RetailBooking) {
        let with_hour = |date, hour: Option<&String>| match hour {
            Some(hour) if !hour.is_empty() => format!("{}  ({hour})", day(date)),
            _ => day(date),
        };
        let summary = self.hotel.map(|hotel| &hotel.summary);
        let arrival = with_hour(booking.checkin, summary.map(|hotel| &hotel.checkin_begin));
        let departure = with_hour(booking.checkout, summary.map(|hotel| &hotel.checkout_time));
        paper.field(&lang::get!("Check-in"), &arrival);
        let until = summary.map_or("", |hotel| hotel.checkin_end.trim());
        if !until.is_empty() {
            paper.field(&lang::get!("Check-in until"), until);
        }
        paper.field(&lang::get!("Check-out"), &departure);
        let min_age = self.hotel.and_then(|hotel| hotel.checkin.min_age);
        if let Some(age) = min_age.filter(|age| *age > 0) {
            paper.field(&lang::get!("Minimum check-in age"), &age.to_string());
        }

        let children = booking.rooms.iter().map(|room| room.children_ages.len()).sum();
        let mut stay = format!(
            "{} {} · {}",
            booking.nights,
            lang::get!("nights"),
            adults(booking.adults.into())
        );
        if children > 0 {
            stay = format!("{stay} · {}", crate::wording::children(children));
        }
        if booking.rooms.len() > 1 {
            stay = format!("{stay} · {} {}", booking.rooms.len(), lang::get!("rooms"));
        }
        paper.field(&lang::get!("Stay"), &stay);
        for (name, value) in rooms(booking, self.platform) {
            paper.field(&name, &value);
        }
        paper.field(&lang::get!("Lead guest"), &guest_of(booking));
        if !booking.special_requests.trim().is_empty() {
            paper.field(&lang::get!("Special requests"), &booking.special_requests);
        }
    }

    /// The taxes are the supplier's own, and the price of the room is what is left of the total.
    fn price(&self, paper: &mut Paper, booking: &RetailBooking, language: &str) {
        if let Some(taxes) = self.taxes.filter(|taxes| !taxes.included.is_empty()) {
            let price = |amount| format!("{} {}", with_cents(amount), taxes.currency);
            if taxes.room_price > 0.0 {
                paper.field(&lang::get!("Room price"), &price(taxes.room_price));
            }
            let total = format!(
                "{} ({})",
                price(taxes.included_total),
                lang::get!("included in the price")
            );
            paper.field(&lang::get!("Taxes and fees"), &total);
            for item in taxes.shown_one_by_one() {
                let amount = with_cents(item.amount);
                paper.detail(&format!("{}: {amount} {}", item.name_in(language), item.currency));
            }
        }
        let total = format!("{} {}", whole(booking.sale_total), booking.currency);
        paper.field(&lang::get!("Total price"), &total);
    }

    fn payable_at_the_hotel(&self, paper: &mut Paper, language: &str) {
        let Some(taxes) = self.taxes else { return };
        if !taxes.at_property.is_empty() {
            paper.rule();
            paper.heading(&lang::get!("Payable at the hotel"));
            for item in &taxes.at_property {
                paper.field(item.name_in(language), &at_the_hotel(item));
            }
            paper.feed(1.0);
            paper.pen(Weight::Regular, 8.5, MUTED);
            let note = lang::get!("Not included in the price; the guest pays these to the hotel.");
            paper.paragraph(4.5, &note);
        }
        let has_lines = !taxes.at_property.is_empty() || (self.with_price && !taxes.included.is_empty());
        if !has_lines {
            return;
        }
        let mut small = |text: &str| {
            paper.feed(2.0);
            paper.pen(Weight::Regular, 8.0, MUTED);
            paper.paragraph(4.0, text);
        };
        if let Some(notice) = legal_notice(taxes.notice) {
            small(&notice);
        }
        // The supplier states the taxes of the whole booking, so nobody can say what the rooms that are left pay.
        if self.booking.status != CANCELLED && self.booking.rooms.iter().any(Room::is_cancelled) {
            small(&lang::get!("Taxes are stated for the original booking."));
        }
    }

    fn remarks(&self, paper: &mut Paper) {
        let remarks = self.platform.map_or(&[][..], |platform| &platform.terms.remarks);
        let remarks: Vec<String> = remarks
            .iter()
            .map(|remark| abeds_content::plain_lines(remark).join("\n"))
            .filter(|remark| !remark.is_empty())
            .collect();
        if !remarks.is_empty() {
            paper.rule();
            paper.heading(&lang::get!("Important information from the hotel"));
            list(paper, &remarks);
        }
    }

    /// Expedia states two lists. Of any other supplier we have one text.
    fn instructions(&self, paper: &mut Paper) {
        let Some(hotel) = self.hotel else { return };
        if !abeds_content::is_expedia(&hotel.summary.property_id) {
            let text = abeds_content::plain_lines(&hotel.checkin_instructions).join("\n");
            if !text.is_empty() {
                paper.rule();
                paper.heading(&lang::get!("Hotel information"));
                paper.pen(Weight::Regular, 8.5, INK);
                paper.paragraph(4.5, &text);
            }
            return;
        }
        let items = not_empty(&hotel.checkin.instructions);
        let special = not_empty(&hotel.checkin.special_instructions);
        if items.is_empty() && special.is_empty() {
            return;
        }
        paper.keep_together(20.0);
        paper.rule();
        paper.heading(&lang::get!("Check-in instructions"));
        list(paper, &items);
        if !special.is_empty() {
            paper.keep_together(20.0);
            subheading(paper, &lang::get!("Special check-in instructions"));
            list(paper, &special);
        }
    }

    fn fees_and_policies(&self, paper: &mut Paper) {
        let Some(hotel) = self.hotel else { return };
        let HotelPolicies { fees, policies, .. } = HotelPolicies::of(hotel);
        let known = [
            ("mandatory", lang::get!("Mandatory fees")),
            ("optional", lang::get!("Optional fees")),
        ];
        lists(paper, &lang::get!("Fees"), &fees, &known);
        let known = [("know_before_you_go", lang::get!("Know before you go"))];
        lists(paper, &lang::get!("Policies"), &policies, &known);
    }

    fn footer(&self, paper: &mut Paper) {
        paper.pen(Weight::Regular, 8.0, MUTED);
        let present = lang::get!("Please present this voucher at check-in.");
        paper.cell(WIDTH / 2.0, 5.0, &present, Align::Left);
        let made_at = format!("{}: {} UTC", lang::get!("Generated"), moment(self.made_at));
        paper.cell(WIDTH / 2.0, 5.0, &made_at, Align::Right);
        paper.feed(5.0);
    }
}

/// What there is to say about the rooms, as names and values. One room takes a line for each thing.
fn rooms(booking: &RetailBooking, platform: Option<&Booking>) -> Vec<(String, String)> {
    if booking.rooms.len() > 1 {
        return every_room(booking, platform);
    }
    let mut lines = vec![
        (lang::get!("Room"), named(&booking.room_name)),
        (lang::get!("Board"), meals(&booking.board_type, &booking.board_name)),
    ];
    lines.extend(only_bed(booking, platform).map(|bed| (lang::get!("Bed type"), bed.to_owned())));
    lines
}

/// The terms of the agency. The hours we keep between them and the supplier's are nobody's business.
fn cancellation(booking: &RetailBooking) -> String {
    let until = booking.agency_deadline.map(moment);
    let is = |refundability: Refundability| booking.refundability == refundability.as_str();
    match until {
        _ if is(Refundability::NonRefundable) => lang::get!("This booking is non-refundable."),
        Some(until) if is(Refundability::PartiallyRefundable) => lang::get!(
            "Free cancellation until :until (UTC). After that the booking is partially refundable: some nights cannot be refunded.",
            until = until
        ),
        // Its first penalty counted from the start, so it was never free.
        None if is(Refundability::PartiallyRefundable) && booking.supplier_deadline.is_some() => lang::get!(
            "This booking is partially refundable from the moment of booking: some nights cannot be refunded. The cancellation terms of your booking apply."
        ),
        Some(until) => lang::get!(
            "Free cancellation until :until (UTC). After that the booking is not refundable.",
            until = until
        ),
        None => lang::get!("Cancellation is subject to the hotel's terms; contact your agency."),
    }
}

/// One part of the paper for a document of the hotel: the lists we know first, and the others by name.
fn lists(paper: &mut Paper, title: &str, document: &BTreeMap<String, Vec<String>>, known: &[(&str, String)]) {
    let is_known = |key: &str| known.iter().any(|(known, _)| *known == key);
    let of = |key: &str| document.get(key).map(|items| not_empty(items)).unwrap_or_default();
    let first = known.iter().map(|(key, name)| (name.clone(), of(key)));
    let others = document.keys().filter(|key| !is_known(key));
    let others = others.map(|key| (readable(key), of(key)));
    let lists = first.chain(others).filter(|(_, items)| !items.is_empty());
    for (at, (name, items)) in lists.enumerate() {
        if at == 0 {
            paper.keep_together(26.0);
            paper.rule();
            paper.heading(title);
        } else {
            paper.keep_together(16.0);
        }
        subheading(paper, &name);
        list(paper, &items);
    }
}

fn subheading(paper: &mut Paper, text: &str) {
    paper.pen(Weight::Bold, 8.5, MUTED);
    paper.line(5.0, text, Align::Left);
}

fn list(paper: &mut Paper, items: &[String]) {
    paper.pen(Weight::Regular, 8.5, INK);
    for item in items {
        paper.paragraph(4.5, &format!("• {item}"));
        paper.feed(1.0);
    }
}

/// `travel_related` as a person would write it.
fn readable(key: &str) -> String {
    let words: Vec<&str> = key.split(['_', '-']).filter(|word| !word.is_empty()).collect();
    let words = words.join(" ");
    let words = words.trim();
    let mut letters = words.chars();
    letters.next().map_or_else(
        || key.to_owned(),
        |first| first.to_uppercase().collect::<String>() + letters.as_str(),
    )
}

fn not_empty(items: &[String]) -> Vec<String> {
    let items = items.iter().map(|item| item.trim());
    items.filter(|item| !item.is_empty()).map(str::to_owned).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_reads_like_words() {
        assert_eq!(readable("travel_related--fees"), "Travel related fees");
        assert_eq!(readable("_"), "_");
    }
}
