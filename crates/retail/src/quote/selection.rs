//! The rates an agent picked in one search. They make one booking, or none at all.

use abeds_foundation::error::ApiError;
use abeds_foundation::json::parse_rfc3339;
use abeds_search::answer;
use abeds_search::offer::{Board, Refundability};
use jiff::Timestamp;

use crate::search::{Run, Sale};

/// One hotel, one supplier, and a rate for every requested room: one for all of them, or one for each.
pub(super) struct Selection {
    pub rates: Vec<Picked>,
    /// The place of each requested room's rate in `rates`.
    by_room: Vec<usize>,
}

/// A rate as the search had it.
#[derive(Clone, Debug)]
pub(super) struct Picked {
    /// Our own hotel, under the name the search showed.
    pub hotel_id: String,
    pub hotel_name: String,
    pub supplier_code: String,
    /// The supplier's own property.
    pub property_id: String,
    pub room_id: String,
    pub room_name: String,
    pub rate_id: String,
    pub board: Board,
    pub board_name: String,
    /// In the supplier's terms, as is the deadline.
    pub refundability: Refundability,
    pub deadline: Option<Timestamp>,
    /// What the agent was going to ask the customer for.
    pub shown_total: f64,
    /// The requested room it is for, or `None` when it is for all.
    pub room: Option<usize>,
}

impl Selection {
    pub fn of(run: &Run, offer_ids: &[String]) -> Result<Self, ApiError> {
        let rooms = run.view.party.len();
        if offer_ids.is_empty() {
            return Err(ApiError::invalid("choose a rate to book").with_field("offer_id"));
        }
        if offer_ids.len() > rooms {
            return Err(ApiError::invalid("choose one rate per room").with_field("offer_ids"));
        }
        let mut rates: Vec<Picked> = Vec::with_capacity(offer_ids.len());
        let mut by_room = vec![None; rooms];
        for (place, picked) in run.rates(offer_ids, Picked::of).into_iter().enumerate() {
            let Some(picked) = picked else {
                let message = "this rate is no longer in the search; search again";
                return Err(ApiError::not_found(message));
            };
            if rates.first().is_some_and(|first| !first.is_sold_with(&picked)) {
                let message = "the rooms of one booking must be booked at one hotel from rates that can be combined";
                return Err(conflict(message));
            }
            match picked.room {
                None if offer_ids.len() > 1 => {
                    return Err(conflict("this rate covers every room; book it on its own"));
                }
                None => by_room.fill(Some(place)),
                Some(room) if by_room[room].is_some() => {
                    let number = room + 1;
                    let message = format!("room {number} has more than one rate; choose one rate per room");
                    return Err(conflict(message));
                }
                Some(room) => by_room[room] = Some(place),
            }
            rates.push(picked);
        }
        if let Some(room) = by_room.iter().position(Option::is_none) {
            let number = room + 1;
            let message = format!("room {number} has no rate; choose a rate for every room");
            return Err(conflict(message));
        }
        Ok(Self {
            rates,
            by_room: by_room.into_iter().flatten().collect(),
        })
    }

    /// The rate of a requested room and its place among the rates.
    pub fn of_room(&self, room: usize) -> (usize, &Picked) {
        let place = self.by_room[room];
        (place, &self.rates[place])
    }

    /// The rate of the first room. A booking has its names.
    pub fn lead(&self) -> &Picked {
        self.of_room(0).1
    }
}

impl Picked {
    fn of(hotel: &answer::Hotel, sale: &Sale) -> Self {
        let Sale { room, plan, rate } = sale;
        Self {
            hotel_id: hotel.property_id.to_owned(),
            hotel_name: hotel.name.to_owned(),
            supplier_code: plan.member_supplier.to_owned(),
            property_id: plan.property_id.to_owned(),
            room_id: room.room_id.to_owned(),
            room_name: sale.room_name().to_owned(),
            rate_id: plan.rate_id.to_owned(),
            board: rate.board_type,
            board_name: rate.board_name.to_owned(),
            refundability: plan.refundability,
            deadline: parse_rfc3339(&plan.cancel_deadline),
            shown_total: rate.price.total,
            room: rate.room_indexes.first().copied().map(usize::from),
        }
    }

    fn is_sold_with(&self, other: &Self) -> bool {
        let seller = |rate: &Self| {
            let Self {
                hotel_id,
                supplier_code,
                property_id,
                ..
            } = rate.clone();
            (hotel_id, supplier_code, property_id)
        };
        seller(self) == seller(other)
    }
}

fn conflict(message: impl Into<String>) -> ApiError {
    ApiError::conflict(message).with_field("offer_ids")
}
