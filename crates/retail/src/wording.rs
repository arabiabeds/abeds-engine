//! What papers and e-mails say in the same words: rooms, meals, days and amounts, in the language that is set.
//!
//! The texts are written in English here and are translated in `lang`.

use std::borrow::Cow;

use abeds_auth::retail::LANGUAGES;
use abeds_db::booking_room::BookingRoom;
use abeds_db::bookings::Booking;
use abeds_db::retail_agencies::Agency;
use abeds_db::retail_bookings::{CANCELLED, RetailBooking, Room};
use abeds_search::round2;
use jiff::Timestamp;
use jiff::civil::Date;
use laravel::lang;

use crate::bookings::rooms::Active;
use crate::taxes::{TAX_RECOVERY, TaxItem};

/// Empty for a booking no supplier has accepted.
pub(crate) fn itinerary_of(booking: &RetailBooking) -> &str {
    booking.itinerary_id.as_deref().unwrap_or_default()
}

pub(crate) fn guest_of(booking: &RetailBooking) -> String {
    let name = format!("{} {}", booking.guest_first_name, booking.guest_last_name);
    name.trim().to_owned()
}

/// The booking without the rooms that were cancelled, and what the others cost.
pub(crate) fn what_is_left(booking: &RetailBooking) -> Cow<'_, RetailBooking> {
    if booking.status == CANCELLED || !booking.rooms.iter().any(Room::is_cancelled) {
        return Cow::Borrowed(booking);
    }
    let active = Active::of(booking, 0.0);
    let mut left = booking.clone();
    left.rooms.retain(|room| !room.is_cancelled());
    left.adults = left.rooms.iter().map(|room| room.adults as i32).sum();
    (left.net_total, left.sale_total) = (active.net_total, active.sale_total);
    if let [room] = &*left.rooms {
        left.room_name.clone_from(&room.room_name);
        left.board_type.clone_from(&room.board_type);
        left.board_name.clone_from(&room.board_name);
    }
    Cow::Owned(left)
}

/// The bed somebody chose for a room. Few suppliers let anybody choose.
pub(crate) fn bed_of(platform: Option<&Booking>, index: i64) -> Option<&str> {
    let rooms = platform.map_or(&[][..], |platform| &platform.rooms);
    let has_bed = |room: &&BookingRoom| room.room_index == index && !room.bed_type.is_empty();
    rooms.iter().rfind(has_bed).map(|room| &*room.bed_type)
}

/// The bed of a booking with a single room, which older bookings do not list.
pub(crate) fn only_bed<'a>(booking: &RetailBooking, platform: Option<&'a Booking>) -> Option<&'a str> {
    bed_of(platform, booking.rooms.first().map_or(0, |room| room.room_index))
}

/// A line for each room of a booking with several: its number, and what is in it for whom.
pub(crate) fn every_room(booking: &RetailBooking, platform: Option<&Booking>) -> Vec<(String, String)> {
    let line = |room: &Room| {
        let mut parts = vec![named(&room.room_name), meals(&room.board_type, &room.board_name)];
        parts.extend(bed_of(platform, room.room_index).map(str::to_owned));
        let mut guests = adults(room.adults);
        if !room.children_ages.is_empty() {
            let ages: Vec<String> = room.children_ages.iter().map(i64::to_string).collect();
            guests = format!("{guests}, {} ({})", children(ages.len()), ages.join(", "));
        }
        parts.push(guests);
        (numbered(room.room_index), parts.join(" · "))
    };
    booking.rooms.iter().map(line).collect()
}

/// `Room 2`, for the index 1.
pub(crate) fn numbered(index: i64) -> String {
    lang::get!("Room :number", number = index + 1)
}

pub(crate) fn named(room: &str) -> String {
    if room.is_empty() { "—" } else { room }.to_owned()
}

/// The board in our words, with the supplier's own beside them when they say something else.
pub(crate) fn meals(code: &str, name: &str) -> String {
    let board = board(code).unwrap_or_else(|| lang::get!("Room only"));
    if name.is_empty() || name.to_lowercase() == board.to_lowercase() {
        board
    } else {
        format!("{board} ({name})")
    }
}

/// What the guest eats, in words. `None` for a code that is none of the usual ones.
pub(crate) fn board(code: &str) -> Option<String> {
    Some(match code {
        "RO" => lang::get!("Room only"),
        "BB" => lang::get!("Bed & breakfast"),
        "HB" => lang::get!("Half board"),
        "FB" => lang::get!("Full board"),
        "AI" => lang::get!("All inclusive"),
        _ => return None,
    })
}

pub(crate) fn adults(count: i64) -> String {
    let adults = if count == 1 {
        lang::get!("adult")
    } else {
        lang::get!("adults")
    };
    format!("{count} {adults}")
}

pub(crate) fn children(count: usize) -> String {
    let children = if count == 1 {
        lang::get!("child")
    } else {
        lang::get!("children")
    };
    format!("{count} {children}")
}

/// What the hotel asks for comes first, because that is what the guest pays.
pub(crate) fn at_the_hotel(item: &TaxItem) -> String {
    let amount = format!("{} {}", with_cents(item.amount), item.currency);
    if item.local_currency.is_empty() || item.local_currency.eq_ignore_ascii_case(item.currency) {
        return amount;
    }
    format!("{} {} ({amount})", with_cents(item.local_amount), item.local_currency)
}

/// The text behind the code of a notice. The words are Expedia's.
pub(crate) fn legal_notice(code: &str) -> Option<String> {
    (code == TAX_RECOVERY).then(|| {
        lang::get!(
            "The taxes are tax recovery charges paid to vendors (e.g. hotels); for details, please see our Terms of Use. Service fees are retained as compensation in servicing your booking and may include fees charged by vendors."
        )
    })
}

/// What an offer promises: nothing.
pub(crate) fn no_promise() -> String {
    lang::get!("Prices are indicative and not held; availability and price are confirmed at booking.")
}

/// The texts that say something, without the spaces around them.
pub(crate) fn joined<'a>(between: &str, texts: impl IntoIterator<Item = &'a str>) -> String {
    let texts = texts.into_iter().map(str::trim).filter(|text| !text.is_empty());
    texts.collect::<Vec<_>>().join(between)
}

pub(crate) fn spoken_by(agency: Option<&Agency>) -> Option<&str> {
    agency.map(|agency| agency.default_language.as_str())
}

pub(crate) fn language_of(wanted: &str, agency: Option<&str>, otherwise: &str) -> String {
    let wanted = match agency {
        Some(spoken) if wanted.is_empty() => spoken,
        _ => wanted,
    };
    let known = LANGUAGES.contains(&wanted);
    if known { wanted } else { otherwise }.to_owned()
}

pub(crate) fn day(date: Date) -> String {
    date.strftime("%d.%m.%Y").to_string()
}

pub(crate) fn moment(at: Timestamp) -> String {
    at.strftime("%d.%m.%Y %H:%M").to_string()
}

/// A price of the retail site, which has no cents.
pub(crate) fn whole(amount: f64) -> String {
    grouped(&format!("{amount:.0}"))
}

pub(crate) fn with_cents(amount: f64) -> String {
    grouped(&format!("{:.2}", round2(amount)))
}

/// Puts a comma between the thousands.
fn grouped(number: &str) -> String {
    let (sign, number) = number.strip_prefix('-').map_or(("", number), |number| ("-", number));
    let digits = number.find('.').unwrap_or(number.len());
    let mut text = String::with_capacity(number.len() + 4);
    for (at, digit) in number.char_indices() {
        if at > 0 && at < digits && (digits - at) % 3 == 0 {
            text.push(',');
        }
        text.push(digit);
    }
    let is_nothing = text.chars().all(|letter| matches!(letter, '0' | '.'));
    if is_nothing { text } else { format!("{sign}{text}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts_are_easy_to_read() {
        assert_eq!(whole(1_234_567.4), "1,234,567");
        assert_eq!(whole(999.0), "999");
        assert_eq!(with_cents(1_234.5), "1,234.50");
        assert_eq!(with_cents(-100_000.129), "-100,000.13");
        assert_eq!(with_cents(-0.001), "0.00");
    }

    #[test]
    fn a_language_without_texts_is_not_taken() {
        assert_eq!(language_of("", Some("tr"), "en"), "tr");
        assert_eq!(language_of("en", Some("tr"), "tr"), "en");
        assert_eq!(language_of("de", Some("en"), "tr"), "tr");
        assert_eq!(language_of("", None, "en"), "en");
    }
}
