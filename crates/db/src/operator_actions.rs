//! `own_portal.retail_operator_actions`: what our operators did to the bookings of agencies, and who it was.
//!
//! The agency only ever reads that it was one of us, so the name stands here and nowhere on its booking. The row `book`
//! is written together with the booking itself.

use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, Transaction};
use serde::Serialize;

use crate::text_array::TextArray;

/// What an operator does to a booking that an agency may have made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Cancel,
    /// The operator made up a supplier's notice that the booking is cancelled.
    SimulatedCancel,
    /// Settles the cancellation of a room that nobody knew the end of.
    SettleRoom,
    /// Has the agency refunded once more for what is cancelled already.
    RetrySettlement,
}

#[derive(Clone, Debug)]
pub struct OperatorAction {
    pub action: Action,
    pub itinerary_id: String,
    pub operator: String,
    /// The rooms that were named, or none for the whole booking.
    pub rooms: Vec<i64>,
}

impl OperatorAction {
    /// Writes nothing when no agency made the booking.
    pub async fn record(&self) -> Result<()> {
        let action = match (self.action, &*self.rooms) {
            (Action::Cancel, []) => "cancel",
            (Action::Cancel, _) => "cancel_rooms",
            (Action::SimulatedCancel, _) => "simulated_cancel",
            (Action::SettleRoom, _) => "settle_room",
            (Action::RetrySettlement, _) => "retry_settlement",
        };
        let rooms: Vec<_> = self.rooms.iter().map(i64::to_string).collect();
        let rooms = TextArray(&rooms);
        db::query!(
            "INSERT INTO own_portal.retail_operator_actions
                 (action, agency_id, retail_booking_id, itinerary_id, operator, organization_id, room_indexes)
             SELECT {action}, ours.agency_id, ours.id, ours.itinerary_id, {self.operator}, a.organization_id,
                    nullif({rooms}, '{{}}')::int[]
             FROM own_portal.retail_bookings ours JOIN own_portal.retail_agencies a ON a.id = ours.agency_id
             WHERE ours.itinerary_id = {self.itinerary_id}"
        )
        .statement()
        .await?;
        Ok(())
    }
}

/// Writes that an operator makes this booking for its agency.
pub async fn record_booking(tx: &mut Transaction<'_>, retail_booking_id: i64, operator: &str) -> Result<()> {
    db::query!(
        tx,
        "INSERT INTO own_portal.retail_operator_actions (action, agency_id, retail_booking_id, operator, organization_id)
         SELECT 'book', ours.agency_id, ours.id, {operator}, a.organization_id
         FROM own_portal.retail_bookings ours JOIN own_portal.retail_agencies a ON a.id = ours.agency_id
         WHERE ours.id = {retail_booking_id}"
    )
    .insert()
    .await?;
    Ok(())
}

/// An operator made the booking for an agency.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct OnBehalf {
    pub retail_booking_id: i64,
    pub agency_id: i64,
    pub agency_name: String,
    pub operator: String,
    /// The user of the agency whose booking it is.
    pub owner_user_id: i64,
    pub owner_name: String,
    pub created_at: Timestamp,
}

/// Something that an operator did to the booking later.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Recorded {
    pub action: String,
    pub operator: String,
    #[db(json)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub room_indexes: Vec<i64>,
    pub created_at: Timestamp,
}

/// `None` when the agency booked itself, and when no agency made the booking.
pub async fn on_behalf(itinerary_id: &str) -> Result<Option<OnBehalf>> {
    db::query!(
        "SELECT ours.id AS retail_booking_id, ours.agency_id, a.name AS agency_name, o.operator,
             ours.user_id AS owner_user_id, u.full_name AS owner_name, o.created_at
         FROM own_portal.retail_operator_actions o
         JOIN own_portal.retail_bookings ours ON ours.id = o.retail_booking_id
         JOIN own_portal.retail_agencies a ON a.id = ours.agency_id
         JOIN own_portal.retail_users u ON u.id = ours.user_id
         WHERE ours.itinerary_id = {itinerary_id} AND o.action = 'book'
         ORDER BY o.id DESC LIMIT 1"
    )
    .select_one_as()
    .await
}

/// The oldest first.
pub async fn after_booking(itinerary_id: &str) -> Result<Vec<Recorded>> {
    db::query!(
        "SELECT o.action, o.operator, to_jsonb(coalesce(o.room_indexes, '{{}}')) AS room_indexes, o.created_at
         FROM own_portal.retail_operator_actions o
         JOIN own_portal.retail_bookings ours ON ours.id = o.retail_booking_id
         WHERE ours.itinerary_id = {itinerary_id} AND o.action <> 'book'
         ORDER BY o.created_at, o.id"
    )
    .select_as()
    .await
}
