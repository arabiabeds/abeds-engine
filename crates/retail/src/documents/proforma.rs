//! What an agency owes us for a booking.
//!
//! It is counted at the agency's own level of the chain and in the currency of its credit, so it says the same as the
//! agency's ledger, to the cent. It is no invoice: that one is made by our accounting after the guest has left.
//!
//! After a cancellation it says what is kept. A room that was cancelled on its own keeps the share of the refund it had
//! then, because the figures of the whole booking can be a cent away from the sum of its rooms.

use abeds_db::retail_bookings::{CANCELLED, Charge, RetailBooking, Room};
use abeds_db::retail_logos::Logo;
use abeds_search::round2;
use jiff::Timestamp;
use laravel::lang;

use super::paper::{ACCENT, Align, MUTED, Paper, WIDTH, Weight};
use super::{letterhead, status};
use crate::bookings::rooms::shares;
use crate::wording::{board, day, guest_of, itinerary_of, moment, with_cents};

#[derive(Debug, PartialEq)]
pub(super) struct Bill {
    currency: String,
    lines: Vec<Line>,
    /// What was charged when it was booked.
    booked: f64,
    /// What the agency owes now, without the tax.
    billed: f64,
    /// What it got back for a booking that was cancelled. `None` for any other, and when nobody has written it down.
    refunded: Option<f64>,
    vat: Option<Vat>,
    /// What the customer's card has paid of it.
    by_card: f64,
}

#[derive(Debug, PartialEq)]
struct Line {
    room: String,
    board: String,
    amount: f64,
    /// The number of a room that was cancelled on its own. The amount is what is kept for it.
    cancelled: Option<i64>,
}

#[derive(Debug, PartialEq)]
struct Vat {
    percent: f64,
    amount: f64,
    total: f64,
}

pub(super) fn number(booking: &RetailBooking) -> String {
    format!("PF-{}", itinerary_of(booking))
}

/// What the booking costs the agency that made it: its own level of the chain, in the currency of its ledger.
pub(crate) fn own_price(booking: &RetailBooking) -> (f64, &str) {
    let (amount, currency) = own_charge(booking).map_or((booking.net_total, ""), |own| {
        (own.credit_amount, &*own.credit_currency)
    });
    let currency = if currency.is_empty() {
        &booking.currency
    } else {
        currency
    };
    (round2(amount), currency)
}

fn own_charge(booking: &RetailBooking) -> Option<&Charge> {
    booking
        .chain
        .iter()
        .find(|charge| charge.agency_id == booking.agency_id)
}

impl Bill {
    /// `vat_percent` comes on top. With 0 there is not a word about it.
    pub fn of(booking: &RetailBooking, vat_percent: f64) -> Self {
        let (booked, currency) = own_price(booking);

        let whole_stay = [Room {
            room_name: booking.room_name.clone(),
            board_type: booking.board_type.clone(),
            board_name: booking.board_name.clone(),
            ..Room::default()
        }];
        let rooms = if booking.rooms.is_empty() {
            &whole_stay[..]
        } else {
            &booking.rooms
        };
        let line = |(share, room): (f64, &Room)| {
            let refunded = round2(share * room.refund_ratio.unwrap_or_default());
            let board = [&room.board_type, &room.board_name];
            Line {
                room: room.room_name.clone(),
                board: board
                    .into_iter()
                    .find(|text| !text.is_empty())
                    .cloned()
                    .unwrap_or_default(),
                amount: if room.is_cancelled() {
                    round2(share - refunded)
                } else {
                    share
                },
                cancelled: room.is_cancelled().then_some(room.room_index + 1),
            }
        };
        let lines: Vec<Line> = shares(booked, rooms).into_iter().zip(rooms).map(line).collect();

        let mut billed = booked;
        let mut refunded = None;
        let is_cancelled = booking.status == CANCELLED;
        if lines.iter().any(|line| line.cancelled.is_some()) {
            billed = round2(lines.iter().fold(0.0, |sum, line| sum + line.amount));
            refunded = is_cancelled.then(|| round2(booked - billed));
        } else if let Some(refund) = booking.agency_refund
            && is_cancelled
            && booking.net_total > 0.0
        {
            let back = round2(booked * (refund / booking.net_total).clamp(0.0, 1.0));
            billed = round2(booked - back);
            refunded = Some(back);
        }
        let vat = (vat_percent > 0.0).then(|| {
            let amount = round2(billed * vat_percent / 100.0);
            Vat {
                percent: vat_percent,
                amount,
                total: round2(billed + amount),
            }
        });
        Self {
            currency: currency.to_owned(),
            lines,
            booked,
            billed,
            refunded,
            vat,
            by_card: own_charge(booking).map_or(0.0, |own| round2(own.card_credit)),
        }
    }

    pub fn paper(&self, booking: &RetailBooking, logo: Option<Logo>, made_at: Timestamp) -> Paper {
        let is_cancelled = booking.status == CANCELLED;
        let title = lang::get!("PROFORMA");
        let number = number(booking);
        let mut paper = Paper::new(format!("{title} {number}"));
        letterhead(&mut paper, logo, &title, 16.0, 3.0);
        paper.pen(Weight::Bold, 9.0, ACCENT);
        paper.line(5.0, &lang::get!("Proforma -- not a tax invoice"), Align::Left);
        if is_cancelled {
            paper.pen(Weight::Bold, 14.0, ACCENT);
            paper.line(9.0, &lang::get!("CANCELLED"), Align::Left);
        }
        paper.rule();

        paper.field(&lang::get!("Proforma number"), &number);
        let issued = booking.created_at.strftime("%d.%m.%Y").to_string();
        paper.field(&lang::get!("Issue date"), &issued);
        paper.field(&lang::get!("Booking reference"), itinerary_of(booking));
        paper.field(&lang::get!("Billed to"), &booking.agency_name);
        paper.rule();
        paper.field(&lang::get!("Hotel"), &booking.hotel_name);
        let (from, to) = (day(booking.checkin), day(booking.checkout));
        let stay = format!("{from} – {to} ({} {})", booking.nights, lang::get!("nights"));
        paper.field(&lang::get!("Stay"), &stay);
        let guest = guest_of(booking);
        if !guest.is_empty() {
            paper.field(&lang::get!("Lead guest"), &guest);
        }
        paper.field(&lang::get!("Booking status"), &status(booking));
        paper.rule();

        self.table(&mut paper);
        paper.rule();
        self.sums(&mut paper, is_cancelled);
        paper.rule();

        let terms = if booking.is_paid_by_card() {
            lang::get!("Paid by the customer's card at booking.")
        } else {
            lang::get!(
                "On the agency's credit account with ArabiaBeds, settled by the agency's payments to its parent."
            )
        };
        paper.field(&lang::get!("Payment terms"), &terms);
        if booking.is_paid_by_card() && self.by_card > 0.0 {
            let paid = format!("{} {}", with_cents(self.by_card), self.currency);
            paper.field(&lang::get!("Paid by card"), &paid);
        }
        paper.feed(2.0);
        paper.pen(Weight::Regular, 8.0, MUTED);
        let note = lang::get!("The tax invoice is issued by ArabiaBeds finance after check-out.");
        paper.line(5.0, &note, Align::Left);
        let made_at = format!("{}: {} UTC", lang::get!("Generated"), moment(made_at));
        paper.line(5.0, &made_at, Align::Right);
        paper
    }

    fn table(&self, paper: &mut Paper) {
        const AMOUNTS: f64 = 42.0;

        paper.pen(Weight::Bold, 9.0, MUTED);
        paper.cell(WIDTH - AMOUNTS, 6.0, &lang::get!("Description"), Align::Left);
        let amounts = format!("{} ({})", lang::get!("Amount"), self.currency);
        paper.cell(AMOUNTS, 6.0, &amounts, Align::Right);
        paper.feed(6.0);
        for line in &self.lines {
            paper.row(&line.text(), &with_cents(line.amount), Weight::Regular);
        }
    }

    fn sums(&self, paper: &mut Paper, is_cancelled: bool) {
        let billed = with_cents(self.billed);
        if let Some(refunded) = self.refunded {
            paper.row(&lang::get!("Booked amount"), &with_cents(self.booked), Weight::Regular);
            paper.row(
                &lang::get!("Refunded to the agency"),
                &with_cents(-refunded),
                Weight::Regular,
            );
            paper.row(&lang::get!("Cancellation charge retained"), &billed, Weight::Bold);
        }
        if let Some(vat) = &self.vat {
            paper.row(&lang::get!("Net amount"), &billed, Weight::Regular);
            let name = format!("{} ({}%)", lang::get!("VAT"), vat.percent);
            paper.row(&name, &with_cents(vat.amount), Weight::Regular);
            let name = format!("{} ({})", lang::get!("Total incl. VAT"), self.currency);
            paper.row(&name, &with_cents(vat.total), Weight::Bold);
        } else if self.refunded.is_none() {
            let name = format!("{} ({})", lang::get!("Total"), self.currency);
            paper.row(&name, &billed, Weight::Bold);
        }
        if is_cancelled && self.refunded.is_none() {
            paper.pen(Weight::Regular, 8.5, MUTED);
            let pending =
                lang::get!("The cancellation refund is not recorded yet; the amount shown is the full charge.");
            paper.paragraph(4.5, &pending);
        }
    }
}

impl Line {
    fn text(&self) -> String {
        if let Some(number) = self.cancelled {
            let text = lang::get!("Cancellation charge, room :number", number = number);
            return match &*self.room {
                "" => text,
                room => format!("{text} ({room})"),
            };
        }
        match board(&self.board).unwrap_or_else(|| self.board.clone()) {
            board if board.is_empty() => self.room.clone(),
            board => format!("{} · {board}", self.room),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bookings::rooms::tests::booking;

    #[test]
    fn a_booking_that_was_cancelled_says_what_is_kept() {
        let mut booking = booking(&[100.0, 50.0]);
        booking.status = CANCELLED.to_owned();
        assert_eq!(Bill::of(&booking, 0.0).refunded, None);

        booking.agency_refund = Some(100.0);
        let bill = Bill::of(&booking, 10.0);
        assert_eq!((bill.booked, bill.refunded, bill.billed), (150.0, Some(100.0), 50.0));
        assert_eq!(bill.vat.unwrap().total, 55.0);
    }

    /// The refund of the booking is not looked at: it can be a cent away from what the ledger says about the rooms.
    #[test]
    fn a_room_that_was_cancelled_keeps_its_own_share() {
        let mut booking = booking(&[100.0, 50.0]);
        booking.rooms[1].status = CANCELLED.to_owned();
        booking.rooms[1].refund_ratio = Some(0.333);
        booking.agency_refund = Some(150.0);
        let bill = Bill::of(&booking, 0.0);
        assert_eq!((bill.refunded, bill.billed), (None, 133.35));
        assert_eq!(bill.lines[1].cancelled, Some(2));

        booking.status = CANCELLED.to_owned();
        assert_eq!(Bill::of(&booking, 0.0).refunded, Some(16.65));
    }
}
