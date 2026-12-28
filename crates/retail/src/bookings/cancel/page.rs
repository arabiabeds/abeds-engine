//! What an agent reads before and after a cancellation. All amounts are those of the booking agency.

use abeds_auth::retail::RetailPrincipal;
use abeds_db::retail_bookings::{CANCELLED, RetailBooking, Room};
use abeds_search::round2;
use jiff::Timestamp;
use serde::Serialize;

use super::money::{Part, RoomRefund, paid_by_card};
use super::plan::{Plan, left};
use crate::bookings::rooms::Active;

#[derive(Debug, Serialize)]
pub struct CancelPage {
    pub booking_id: i64,
    pub status: String,
    pub currency: String,
    /// For the rooms that are cancelled now. When there is none, for those that were cancelled before.
    pub refund: f64,
    pub penalty: f64,
    /// The part of the refund that the customer gets back on the card.
    #[serde(skip_serializing_if = "is_zero")]
    pub card_refund: f64,
    /// The agency's free time is over, and ours is not.
    #[serde(rename = "in_buffer")]
    pub is_in_buffer: bool,
    #[serde(rename = "free")]
    pub is_free: bool,
    pub cancel_deadline: Option<Timestamp>,
    /// `None` when the booking is cancelled as one.
    #[serde(flatten)]
    pub by_room: Option<CancelledByRoom>,
}

#[derive(Debug, Serialize)]
pub struct CancelledByRoom {
    /// The rooms the request is about.
    pub room_indexes: Vec<i64>,
    pub rooms: Vec<RoomLine>,
    #[serde(rename = "partially_cancelled", skip_serializing_if = "std::ops::Not::not")]
    pub is_partially_cancelled: bool,
    /// What is booked: after a cancellation without the rooms it took, in a question with them.
    pub active_room_count: usize,
    pub active_net_total: f64,
    pub active_sale_total: f64,
    /// Only in the answer to a question.
    #[serde(flatten)]
    pub remaining: Option<Remaining>,
}

#[derive(Debug, Serialize)]
pub struct RoomLine {
    pub room_index: i64,
    pub room_name: String,
    pub refund: f64,
    pub penalty: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub card_refund: f64,
    #[serde(rename = "free")]
    pub is_free: bool,
    #[serde(rename = "already_cancelled", skip_serializing_if = "std::ops::Not::not")]
    pub was_cancelled: bool,
}

/// What would still be booked.
#[derive(Debug, Serialize)]
pub struct Remaining {
    #[serde(rename = "remaining_room_count")]
    pub room_count: usize,
    #[serde(rename = "remaining_room_indexes")]
    pub room_indexes: Vec<i64>,
    #[serde(rename = "remaining_net_total")]
    pub net_total: f64,
    #[serde(rename = "remaining_sale_total")]
    pub sale_total: f64,
    /// What the viewer's agency is charged. `None` when it is not in the chain of the booking.
    #[serde(rename = "remaining_my_cost", skip_serializing_if = "Option::is_none")]
    pub my_cost: Option<f64>,
}

impl CancelPage {
    /// `card_share` is what the cards get back of what they paid.
    pub(super) fn of_whole(booking: &RetailBooking, part: Part, card_share: f64, status: &str) -> Self {
        let refund = round2(booking.net_total * part.share);
        Self {
            refund,
            penalty: round2(booking.net_total - refund),
            card_refund: round2(paid_by_card(booking) * card_share),
            is_in_buffer: part.is_in_buffer,
            is_free: part.is_free(),
            by_room: None,
            ..Self::empty(booking, status)
        }
    }

    /// `booking` has the rooms as the answer shows them, and `cancelled` are those the request takes.
    pub(super) fn of_rooms(booking: &RetailBooking, plan: Plan, cancelled: &[RoomRefund]) -> Self {
        let line = |index: &i64| {
            let room = booking.rooms.iter().find(|room| room.room_index == *index)?;
            let refund = cancelled.iter().find(|refund| refund.index == *index);
            refund
                .map(|refund| RoomLine::new(room, refund))
                .or_else(|| room.is_cancelled().then(|| RoomLine::earlier(room)))
        };
        let rooms: Vec<RoomLine> = plan.covered.iter().filter_map(line).collect();
        let is_replay = cancelled.is_empty();
        let counted = rooms.iter().filter(|line| is_replay || !line.was_cancelled);
        let sum = |amount: fn(&RoomLine) -> f64| round2(counted.clone().fold(0.0, |sum, line| sum + amount(line)));
        let (refund, penalty) = (sum(|line| line.refund), sum(|line| line.penalty));
        let active = Active::of(booking, 0.0);
        Self {
            refund,
            penalty,
            card_refund: sum(|line| line.card_refund),
            is_in_buffer: cancelled.iter().any(|room| room.part.is_in_buffer),
            is_free: if is_replay {
                refund > 0.0 && penalty == 0.0
            } else {
                cancelled.iter().all(|room| room.part.is_free())
            },
            by_room: Some(CancelledByRoom {
                room_indexes: plan.covered,
                rooms,
                is_partially_cancelled: booking.status != CANCELLED && booking.rooms.iter().any(Room::is_cancelled),
                active_room_count: active.count,
                active_net_total: active.net_total,
                active_sale_total: active.sale_total,
                remaining: None,
            }),
            ..Self::empty(booking, &booking.status)
        }
    }

    /// Adds what would be left: `after` is the booking without the rooms the request takes.
    pub(super) fn with_remaining(mut self, who: &RetailPrincipal, after: &RetailBooking) -> Self {
        let own = after.chain.iter().find(|charge| charge.agency_id == who.user.agency_id);
        let active = Active::of(after, own.map_or(0.0, |own| own.net_total));
        if let Some(by_room) = &mut self.by_room {
            by_room.remaining = Some(Remaining {
                room_count: active.count,
                room_indexes: left(after),
                net_total: active.net_total,
                sale_total: active.sale_total,
                my_cost: own.map(|_| active.my_cost),
            });
        }
        self
    }

    fn empty(booking: &RetailBooking, status: &str) -> Self {
        Self {
            booking_id: booking.id,
            status: status.to_owned(),
            currency: booking.currency.clone(),
            refund: 0.0,
            penalty: 0.0,
            card_refund: 0.0,
            is_in_buffer: false,
            is_free: false,
            cancel_deadline: booking.agency_deadline,
            by_room: None,
        }
    }
}

impl RoomLine {
    fn new(room: &Room, refund: &RoomRefund) -> Self {
        Self {
            room_index: room.room_index,
            room_name: room.room_name.clone(),
            refund: refund.refund,
            penalty: refund.penalty,
            card_refund: refund.card,
            is_free: refund.part.is_free(),
            was_cancelled: false,
        }
    }

    /// With the figures of then.
    fn earlier(room: &Room) -> Self {
        let refund = room.agency_refund.unwrap_or(0.0);
        let penalty = room.agency_penalty.unwrap_or(0.0);
        Self {
            room_index: room.room_index,
            room_name: room.room_name.clone(),
            refund,
            penalty,
            card_refund: 0.0,
            is_free: match room.refund_ratio {
                Some(share) => Part {
                    share,
                    is_in_buffer: false,
                }
                .is_free(),
                None => refund > 0.0 && penalty == 0.0,
            },
            was_cancelled: true,
        }
    }
}

fn is_zero(amount: &f64) -> bool {
    *amount == 0.0
}
