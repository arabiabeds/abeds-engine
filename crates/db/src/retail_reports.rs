//! What a report says about the bookings of [`retail_bookings`](crate::retail_bookings): their sums, and a short row for
//! each. The database adds up and leaves out what no report shows, so that a long period takes little memory here.
//!
//! What a booking costs is what the agency whose report it is was charged. The chain of a booking has that too when an
//! agency below made it.
//!
//! The bookings of an API client that is linked to an agency are in the reports of that agency too. They are the
//! platform's own rows, [`bookings`](crate::bookings), and cost what is left of their price: see [`still_booked!`].

use jiff::Timestamp;
use jiff::civil::Date;
use laravel::Result;
use laravel::db::{self, AssertSqlSafe};

use crate::bookings;
use crate::retail_bookings::{CANCELLED, CONFIRMED, Filter, ON_REQUEST};

/// What the bookings of one agency in one currency come to.
#[derive(Clone, Debug, db::FromRow)]
pub struct Turnover {
    pub agency_id: i64,
    pub currency: String,
    pub bookings: i64,
    pub confirmed: i64,
    pub on_request: i64,
    pub cancelled: i64,
    pub by_card: i64,
    pub sale: f64,
    pub cost: f64,
    pub refund: f64,
}

/// The sums of a list, those with the newest booking first.
pub async fn turnover(filter: &Filter<'_>) -> Result<Vec<Turnover>> {
    let viewer = filter.above;
    filter
        .query()
        .select([db::raw!(
            "b.agency_id, b.currency, count(*) AS bookings,
             count(*) FILTER (WHERE b.status = {CONFIRMED}) AS confirmed,
             count(*) FILTER (WHERE b.status = {ON_REQUEST}) AS on_request,
             count(*) FILTER (WHERE b.status = {CANCELLED}) AS cancelled,
             count(*) FILTER (WHERE b.payment_method = 'card') AS by_card,
             sum(b.sale_total)::float8 AS sale,
             coalesce(sum((SELECT (level->>'net_total')::numeric FROM jsonb_array_elements(b.chain) AS level
                           WHERE (level->>'agency_id')::bigint = {viewer} LIMIT 1)), 0)::float8 AS cost,
             coalesce(sum(b.agency_refund), 0)::float8 AS refund"
        )])
        .group_by(["b.agency_id", "b.currency"])
        .latest(db::raw!("max(b.created_at)"))
        .latest(db::raw!("(array_agg(b.id ORDER BY b.created_at DESC, b.id DESC))[1]"))
        .get()
        .await
}

/// A booking as a row of a file.
#[derive(Clone, Debug, db::FromRow)]
pub struct Line {
    pub created_at: Timestamp,
    pub itinerary_id: String,
    pub hotel_confirmation_number: String,
    pub agency_name: String,
    pub user_name: String,
    pub hotel_name: String,
    pub room_name: String,
    pub board_type: String,
    pub checkin: Date,
    pub checkout: Date,
    pub nights: i32,
    pub guest: String,
    pub status: String,
    pub payment_method: String,
    pub currency: String,
    pub sale_total: f64,
    pub cost: f64,
    pub refund: f64,
    pub cancelled_at: Option<Timestamp>,
}

/// The bookings of a list, the newest first and at most `most` of them.
pub async fn lines(filter: &Filter<'_>, most: u64) -> Result<Vec<Line>> {
    let viewer = filter.above;
    filter
        .query()
        .select([db::raw!(
            "b.created_at, coalesce(b.itinerary_id, '') AS itinerary_id,
             coalesce((SELECT btrim(p.hcn) FROM own_portal.bookings p
                       WHERE b.status IN ({CONFIRMED}, {ON_REQUEST}) AND p.itinerary_id = b.itinerary_id
                         AND p.client_id = 'retail:agency:' || b.agency_id), '') AS hotel_confirmation_number,
             a.name AS agency_name,
             CASE WHEN EXISTS (SELECT 1 FROM own_portal.retail_operator_actions ours
                               WHERE ours.retail_booking_id = b.id AND ours.action = 'book')
                  THEN 'ArabiaBeds' ELSE u.full_name END AS user_name,
             b.hotel_name, b.room_name, b.board_type, b.checkin, b.checkout, b.nights,
             btrim(b.guest_first_name || ' ' || b.guest_last_name) AS guest, b.status, b.payment_method, b.currency,
             b.sale_total::float8 AS sale_total,
             coalesce((SELECT (level->>'net_total')::numeric FROM jsonb_array_elements(b.chain) AS level
                       WHERE (level->>'agency_id')::bigint = {viewer} LIMIT 1), 0)::float8 AS cost,
             coalesce(b.agency_refund, 0)::float8 AS refund, b.cancelled_at"
        )])
        .latest("b.created_at")
        .latest("b.id")
        .limit(most)
        .get()
        .await
}

// The price of a booking without its cancelled rooms. A cancelled room was refunded and charged its part of the price.
macro_rules! still_booked {
    () => {
        "greatest(0, round(total_amount - (
             SELECT coalesce(sum(coalesce((room->>'refund_amount')::numeric, 0)
                               + coalesce((room->>'penalty_amount')::numeric, 0)), 0)
             FROM jsonb_array_elements(CASE jsonb_typeof(rooms) WHEN 'array' THEN rooms ELSE '[]' END) AS room
             WHERE room->>'status' = 'CANCELLED'), 2))::float8"
    };
}

/// What the bookings of an API client in one status and one currency come to.
#[derive(Clone, Debug, db::FromRow)]
pub struct ClientTurnover {
    /// In capitals.
    pub status: String,
    pub currency: String,
    pub bookings: i64,
    pub still_booked: f64,
}

pub async fn client_turnover(filter: &bookings::Filter<'_>) -> Result<Vec<ClientTurnover>> {
    let still_booked = concat!("sum(", still_booked!(), ") AS still_booked");
    filter
        .query()
        .select([
            db::raw!("upper(status) AS status, currency, count(*) AS bookings"),
            db::raw!(AssertSqlSafe(still_booked)),
        ])
        .group_by([db::raw!("upper(status)"), db::raw!("currency")])
        .get()
        .await
}

/// A booking of an API client as a row of a file.
#[derive(Clone, Debug, db::FromRow)]
pub struct ClientLine {
    pub created_at: Timestamp,
    pub itinerary_id: String,
    pub hotel_name: String,
    pub room_name: String,
    pub board_type: String,
    pub checkin: Date,
    pub checkout: Date,
    pub guest: String,
    pub status: String,
    pub currency: String,
    pub still_booked: f64,
}

/// The bookings of a list, the newest first and at most `most` of them.
pub async fn client_lines(filter: &bookings::Filter<'_>, most: u64) -> Result<Vec<ClientLine>> {
    filter
        .query()
        .select([
            db::raw!(
                "created_at, itinerary_id, coalesce(property_name, '') AS hotel_name,
                 coalesce(room_name, '') AS room_name, coalesce(rooms->0->>'board_type', '') AS board_type,
                 checkin_date AS checkin, checkout_date AS checkout,
                 btrim(customer_first_name || ' ' || customer_last_name) AS guest,
                 status, currency"
            ),
            db::raw!(AssertSqlSafe(concat!(still_booked!(), " AS still_booked"))),
        ])
        .latest("created_at")
        .latest("itinerary_id")
        .limit(most)
        .get()
        .await
}
