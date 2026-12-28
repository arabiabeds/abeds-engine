//! The offers one quote prices together.
//!
//! A supplier either prices all requested rooms at once, and one offer is enough, or it prices every
//! room on its own. Then the client names one rate per room, and they are booked as one reservation.
//! That works only for offers of one supplier account, one hotel and one search which together price
//! every requested room exactly once.

use abeds_search::{Found, LiveOffer};
use abeds_supplier::RoomOccupancy;
use jiff::Timestamp;

use crate::amounts::sum;
use crate::failure::Failure;

/// An offer, and the id by which the client named it.
pub(crate) struct Picked {
    pub id: String,
    pub live: LiveOffer,
}

/// Offers that can be quoted together.
pub(crate) struct Selection<'a> {
    pub offers: Vec<Item<'a>>,
    /// For every requested room the place in `offers` of the one that prices it.
    by_room: Vec<usize>,
}

pub(crate) struct Item<'a> {
    pub id: &'a str,
    pub live: &'a LiveOffer,
    pub found: Found<'a>,
}

impl<'a> Selection<'a> {
    /// `offers` holds at least one, and none of them twice.
    pub fn plan(offers: &'a [Picked]) -> Result<Self, Failure> {
        let offers: Vec<Item> = offers.iter().map(Item::new).collect();
        let first = &offers[0];
        for other in &offers[1..] {
            if !first.is_sold_with(other) {
                return refused(
                    "rate_ids name rates of different suppliers; one quote books the rooms of one supplier",
                );
            }
            if !first.is_in_the_hotel_of(other) {
                return refused("rate_ids name rates of different hotels; one quote books the rooms of one hotel");
            }
            if !first.is_of_the_search_of(other) {
                return refused(
                    "rate_ids name rates of different searches (dates or rooms differ); quote rates of one search",
                );
            }
        }
        let covers = offers.iter().map(|item| &item.found.offer.room_indexes[..]);
        let by_room = partition(first.requested_rooms(), covers)?;
        Ok(Self { offers, by_room })
    }

    /// The offer that prices the first requested room. The hold and the booking carry its names.
    pub fn lead(&self) -> &Item<'a> {
        self.of_room(0)
    }

    pub fn of_room(&self, room: usize) -> &Item<'a> {
        &self.offers[self.by_room[room]]
    }

    pub fn rooms(&self) -> usize {
        self.by_room.len()
    }

    /// The requested rooms that the offer at this place prices.
    pub fn rooms_of(&self, offer: usize) -> impl Iterator<Item = usize> {
        let rooms = self.by_room.iter().enumerate();
        rooms.filter(move |&(_, &of)| of == offer).map(|(room, _)| room)
    }

    /// Several offers, which only some suppliers can book as one reservation.
    pub fn is_combined(&self) -> bool {
        self.offers.len() > 1
    }

    /// What the supplier needs to confirm the offers, the one of the first room first.
    pub fn states(&self) -> Vec<&'a [u8]> {
        let mut places: Vec<usize> = Vec::with_capacity(self.offers.len());
        for &place in &self.by_room {
            if !places.contains(&place) {
                places.push(place);
            }
        }
        places.into_iter().map(|place| self.offers[place].found.state).collect()
    }

    /// When the first of the offers can no longer be quoted.
    pub fn expires_at(&self) -> Timestamp {
        let times = self.offers.iter().map(|item| item.live.expires_at);
        times.min().expect("a selection has an offer")
    }

    /// What the search showed for each offer, in the order the client named them.
    pub fn searched_totals(&self) -> Vec<f64> {
        self.offers.iter().map(|item| item.found.offer.total_amount).collect()
    }

    /// What the search showed for all rooms, or `None` when an offer had no price.
    pub fn searched_total(&self) -> Option<f64> {
        let totals = self.searched_totals();
        totals.iter().all(|&total| total > 0.0).then(|| sum(totals))
    }
}

impl<'a> Item<'a> {
    pub fn new(picked: &'a Picked) -> Self {
        Self {
            id: &picked.id,
            live: &picked.live,
            found: picked.live.found(),
        }
    }

    pub fn party(&self) -> &'a [RoomOccupancy] {
        &self.live.search.party
    }

    pub fn requested_rooms(&self) -> usize {
        self.party().len().max(1)
    }

    /// The bed the id stands for, in the supplier's wording; empty when the rate has no choice.
    pub fn bed(&self) -> &str {
        let options = &self.found.offer.bed_options;
        options.get(self.found.bed).map_or("", |bed| bed.description)
    }

    /// The adults the offer is for: those of its room when it prices a single one, else of the whole
    /// party. It is what a client sends back as `occupancy`.
    pub fn adults(&self) -> u32 {
        let party = self.party();
        if let [room] = self.found.offer.room_indexes[..]
            && let Some(room) = party.get(usize::from(room))
        {
            return room.adults.max(1);
        }
        match party.iter().map(|room| room.adults).sum() {
            0 => 2,
            adults => adults,
        }
    }

    fn is_sold_with(&self, other: &Self) -> bool {
        self.live.seller == other.live.seller && self.found.offer.supplier_code == other.found.offer.supplier_code
    }

    fn is_in_the_hotel_of(&self, other: &Self) -> bool {
        self.found.hotel_id == other.found.hotel_id && self.found.offer.property_id == other.found.offer.property_id
    }

    /// Two searches for the same are as good as one.
    fn is_of_the_search_of(&self, other: &Self) -> bool {
        let (search, others) = (&self.live.search, &other.live.search);
        (search.checkin, search.checkout, &search.party) == (others.checkin, others.checkout, &others.party)
            && self.found.offer.currency == other.found.offer.currency
    }
}

/// Gives every requested room the place of the offer that prices it. A cover lists the rooms of one
/// offer, and an empty one means all of them.
pub(crate) fn partition<'c>(rooms: usize, covers: impl IntoIterator<Item = &'c [u8]>) -> Result<Vec<usize>, Failure> {
    let covers: Vec<&[u8]> = covers.into_iter().collect();
    let mut by_room = vec![None; rooms];
    for (place, cover) in covers.iter().enumerate() {
        if cover.is_empty() {
            if covers.len() > 1 {
                return refused(format!(
                    "rate_ids[{place}] prices every requested room; quote it on its own"
                ));
            }
            by_room.fill(Some(place));
        }
        for &room in *cover {
            let Some(taken) = by_room.get_mut(usize::from(room)) else {
                return refused(format!(
                    "rate_ids[{place}] prices room index {room}, which the search did not request"
                ));
            };
            if taken.replace(place).is_some() {
                return refused(format!(
                    "room index {room} is priced by more than one of rate_ids; send one rate per requested room"
                ));
            }
        }
    }

    let missing = by_room.iter().enumerate().filter(|(_, place)| place.is_none());
    let missing: Vec<String> = missing.map(|(room, _)| room.to_string()).collect();
    if !missing.is_empty() {
        return refused(format!(
            "room index {} has no rate; send one of its rate_ids for every requested room",
            missing.join(", ")
        ));
    }
    Ok(by_room.into_iter().flatten().collect())
}

pub(crate) fn refused<T>(message: impl Into<String>) -> Result<T, Failure> {
    Err(Failure::Selection(message.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(rooms: usize, covers: &[&[u8]]) -> String {
        match partition(rooms, covers.iter().copied()) {
            Err(Failure::Selection(message)) => message,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn every_room_has_exactly_one_offer() {
        let places = |rooms, covers: &[&[u8]]| partition(rooms, covers.iter().copied()).unwrap();
        assert_eq!(places(3, &[&[]]), [0, 0, 0]);
        assert_eq!(places(3, &[&[2, 0], &[1]]), [0, 1, 0]);

        assert_eq!(
            message(2, &[&[0], &[]]),
            "rate_ids[1] prices every requested room; quote it on its own"
        );
        assert_eq!(
            message(2, &[&[0], &[2]]),
            "rate_ids[1] prices room index 2, which the search did not request"
        );
        assert_eq!(
            message(2, &[&[0], &[0]]),
            "room index 0 is priced by more than one of rate_ids; send one rate per requested room"
        );
        assert_eq!(
            message(4, &[&[1], &[2]]),
            "room index 0, 3 has no rate; send one of its rate_ids for every requested room"
        );
    }
}
