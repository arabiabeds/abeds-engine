//! How much there is, counted.

use laravel::Result;
use laravel::db;
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, db::FromRow)]
pub struct Counts {
    pub properties: i64,
    pub rooms: i64,
    pub room_tags: i64,
    pub regions: i64,
    pub bookings: i64,
}

/// Counts the catalogue and the bookings of one client, or of all when `client_id` is `None`.
///
/// Only our own staff may see the bookings of all: the number tells how much we sell. An attempt that
/// is still running or has failed is no booking.
///
/// The counts are exact and read whole tables. The planner's estimates have been off by almost half.
pub async fn counts(client_id: Option<&str>) -> Result<Counts> {
    let counts = db::query!(
        "SELECT (SELECT count(*) FROM own_portal.properties) AS properties,
                (SELECT count(*) FROM own_portal.rooms) AS rooms,
                (SELECT count(*) FROM own_portal.room_tags) AS room_tags,
                (SELECT count(*) FROM own_portal.regions) AS regions,
                (SELECT count(*) FROM own_portal.bookings
                 WHERE status NOT IN ('BOOKING', 'FAILED')
                   AND ({client_id}::text IS NULL OR client_id = {client_id})) AS bookings"
    );
    let counts: Option<Counts> = counts.select_one_as().await?;
    counts.ok_or_else(|| laravel::Error::msg("counting gave no row"))
}

/// The bookings of all clients, as our operators see them on their first page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, db::FromRow)]
pub struct Overview {
    pub total_bookings: i64,
    pub confirmed_bookings: i64,
    pub cancelled_bookings: i64,
    pub pending_bookings: i64,
    /// Confirmed, and the hotel has not told its number yet.
    pub unassigned_hcn_bookings: i64,
    /// What suppliers told us in the last 24 hours.
    pub recent_webhooks_24h: i64,
}

/// What is confirmed in one currency. Amounts of different currencies are never added up.
#[derive(Clone, Debug, PartialEq, Serialize, db::FromRow)]
pub struct Volume {
    pub currency: String,
    pub amount: f64,
    pub count: i64,
}

/// An attempt that is still running or has failed is no booking here either.
pub async fn overview() -> Result<Overview> {
    let overview = db::query!(
        "SELECT count(*) AS total_bookings,
                count(*) FILTER (WHERE status = 'CONFIRMED') AS confirmed_bookings,
                count(*) FILTER (WHERE status = 'CANCELLED') AS cancelled_bookings,
                count(*) FILTER (WHERE status = 'PENDING') AS pending_bookings,
                count(*) FILTER (WHERE status = 'CONFIRMED' AND coalesce(btrim(hcn), '') = '')
                    AS unassigned_hcn_bookings,
                (SELECT count(*) FROM own_portal.push_notifications
                 WHERE created_at >= now() - interval '24 hours') AS recent_webhooks_24h
         FROM own_portal.bookings WHERE status NOT IN ('BOOKING', 'FAILED')"
    );
    let overview: Option<Overview> = overview.select_one_as().await?;
    overview.ok_or_else(|| laravel::Error::msg("counting gave no row"))
}

/// The largest amount first.
pub async fn volumes() -> Result<Vec<Volume>> {
    db::query!(
        "SELECT currency, coalesce(sum(total_amount), 0)::float8 AS amount, count(*) AS count
         FROM own_portal.bookings WHERE status = 'CONFIRMED'
         GROUP BY currency ORDER BY sum(total_amount) DESC, currency"
    )
    .select_as()
    .await
}
