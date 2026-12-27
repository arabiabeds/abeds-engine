//! The conversation about a booking.

use jiff::Timestamp;
use laravel::Result;
use laravel::db;

#[derive(Clone, Debug, PartialEq, Eq, db::FromRow)]
pub struct Message {
    pub message_id: String,
    pub itinerary_id: String,
    /// `GUEST`, `PROPERTY` or `SYSTEM`.
    pub sender_type: String,
    pub sender_name: String,
    pub text: String,
    pub category: String,
    pub created_at: Timestamp,
}

/// Its time is the moment it is written, whatever the message says.
pub async fn write(message: &Message) -> Result<()> {
    let Message {
        message_id,
        itinerary_id,
        sender_type,
        sender_name,
        text,
        category,
        ..
    } = message;
    db::query!(
        "INSERT INTO own_portal.property_messages
             (message_id, itinerary_id, sender_type, sender_name, message_text, category, created_at)
         VALUES ({message_id}, {itinerary_id}, {sender_type}, {sender_name}, {text}, {category}, now())"
    )
    .insert()
    .await?;
    Ok(())
}

/// The messages about a booking, the oldest first. The table does not know whose booking it is, so that has
/// to be checked before.
pub async fn of_booking(itinerary_id: &str) -> Result<Vec<Message>> {
    db::query!(
        "SELECT message_id, itinerary_id, sender_type, sender_name, message_text AS text,
                coalesce(category, 'GENERAL') AS category, created_at
         FROM own_portal.property_messages
         WHERE itinerary_id = {itinerary_id}
         ORDER BY created_at, message_id"
    )
    .select_as()
    .await
}
