//! `own_portal.retail_offers` and `retail_offer_lines`: what agents propose to their customers before anything is booked.
//!
//! A line is a rate as a search showed it when it was added, and stays like that. All the agent changes is what comes on
//! top of it, and the database adds that up, because a list shows the sums of offers whose lines nobody reads:
//!
//! ```text
//! net          what the agency pays
//! commission   a part of net
//! markup       an amount, or a part of net and commission
//! customer     all three together
//! ```
//!
//! Every step is rounded to whole cents, so what a customer sees of the lines makes the total they see.

use abeds_foundation::json;
use jiff::Timestamp;
use jiff::civil::Date;
use laravel::Result;
use laravel::db::{self, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::retail_agencies::Reach;
use crate::retail_bookings::size_of_page;
use crate::{Money, pattern};

/// The markup of a line is an amount.
pub const AMOUNT: &str = "amount";
/// The markup of a line is a part of what stands before it.
pub const PERCENT: &str = "percent";

/// What a line costs, or a whole offer.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Price {
    pub net: f64,
    pub commission: f64,
    pub markup: f64,
    pub customer: f64,
}

#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Offer {
    pub id: i64,
    pub agency_id: i64,
    pub agency_name: String,
    /// Who made it.
    pub user_id: i64,
    pub user_name: String,
    pub title: String,
    pub customer_name: String,
    pub notes: String,
    /// That of its first line. Empty until there is one.
    pub currency: String,
    /// `draft`, or `sent` once a customer has got it.
    pub status: String,
    pub last_sent_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub line_count: i64,
    /// How many different ones the lines are about.
    pub hotels: i64,
    #[db(json)]
    pub total: Price,
}

#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Line {
    pub id: i64,
    pub offer_id: i64,
    pub property_id: String,
    pub hotel_name: String,
    pub hotel_stars: f64,
    pub hotel_address: String,
    pub hotel_city: String,
    pub country_code: String,
    pub image_url: String,
    pub room_name: String,
    pub board_type: String,
    pub board_name: String,
    /// In the agency's terms, as is the deadline.
    pub refundability: String,
    pub cancel_deadline: Option<Timestamp>,
    pub deadline_known: bool,
    pub checkin: Date,
    pub checkout: Date,
    pub nights: i32,
    /// The party that was searched for.
    #[db(json)]
    pub occupancies: Vec<Party>,
    /// The rooms of the party it is for, counted from 0. Empty when it is for all of them.
    #[db(json)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub room_indexes: Vec<i64>,
    pub currency: String,
    pub base_amount: f64,
    pub commission_percent: f64,
    /// [`AMOUNT`] or [`PERCENT`].
    pub markup_mode: String,
    pub markup_value: f64,
    pub position: i32,
    #[db(json)]
    #[serde(flatten)]
    pub price: Price,
}

/// The guests of one room.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Party {
    pub adults: i64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children_ages: Vec<i64>,
}

// Macros, because `concat!` takes literals only.
macro_rules! lines {
    () => {
        "(SELECT l.*, commission, markup, l.base_amount + commission + markup AS customer
          FROM own_portal.retail_offer_lines l
          CROSS JOIN LATERAL (SELECT round(l.base_amount * l.commission_percent / 100, 2)) AS c (commission)
          CROSS JOIN LATERAL (
              SELECT CASE l.markup_mode WHEN 'percent' THEN round((l.base_amount + commission) * l.markup_value / 100, 2)
                                        ELSE round(l.markup_value, 2) END) AS m (markup))"
    };
}

/// The offers of a statement that chooses some rows of the table, with their sums. Nothing is added up for the others.
macro_rules! select_offers {
    ($chosen:expr) => {
        concat!(
            "SELECT o.id, o.agency_id, a.name AS agency_name, o.user_id, u.full_name AS user_name, o.title,
                 o.customer_name, o.notes, o.currency, o.status, o.last_sent_at, o.created_at, o.updated_at,
                 s.line_count, s.hotels, s.total
             FROM (",
            $chosen,
            ") AS o
             JOIN own_portal.retail_agencies a ON a.id = o.agency_id
             JOIN own_portal.retail_users u ON u.id = o.user_id
             CROSS JOIN LATERAL (
                 SELECT count(*) AS line_count, count(DISTINCT l.property_id) AS hotels,
                     jsonb_build_object('net', coalesce(sum(l.base_amount), 0),
                         'commission', coalesce(sum(l.commission), 0), 'markup', coalesce(sum(l.markup), 0),
                         'customer', coalesce(sum(l.customer), 0)) AS total
                 FROM ",
            lines!(),
            " AS l WHERE l.offer_id = o.id) AS s
             ORDER BY o.updated_at DESC, o.id DESC"
        )
    };
}

/// `$1` and `$2` are those of a [`Reach`].
macro_rules! within_reach {
    () => {
        "FROM own_portal.retail_offers
         WHERE agency_id IN (SELECT descendant_id FROM own_portal.retail_agency_closure WHERE ancestor_id = $1)
             AND ($2::bigint IS NULL OR user_id = $2)"
    };
}

pub async fn find(id: i64) -> Result<Option<Offer>> {
    db::default_connection()?
        .query(select_offers!("SELECT * FROM own_portal.retail_offers WHERE id = $1"))
        .bind(id)
        .select_one_as()
        .await
}

pub async fn find_within(reach: Reach, id: i64) -> Result<Option<Offer>> {
    db::default_connection()?
        .query(select_offers!(concat!("SELECT * ", within_reach!(), " AND id = $3")))
        .bind(reach.above)
        .bind(reach.user_id)
        .bind(id)
        .select_one_as()
        .await
}

/// One page of the offers with this text in the title or in the customer's name, the last changed first, and how many
/// there are.
pub async fn page(reach: Reach, text: &str, limit: i64, offset: i64) -> Result<(i64, Vec<Offer>)> {
    let text = pattern::containing(text.trim());
    let total = db::default_connection()?
        .query(concat!(
            "SELECT count(*) ",
            within_reach!(),
            " AND (title ILIKE $3 OR customer_name ILIKE $3)"
        ))
        .bind(reach.above)
        .bind(reach.user_id)
        .bind(&text)
        .scalar::<i64>()
        .await?;
    let offers = db::default_connection()?
        .query(select_offers!(concat!(
            "SELECT * ",
            within_reach!(),
            " AND (title ILIKE $3 OR customer_name ILIKE $3)
             ORDER BY updated_at DESC, id DESC LIMIT $4 OFFSET $5"
        )))
        .bind(reach.above)
        .bind(reach.user_id)
        .bind(&text)
        .bind(size_of_page(limit))
        .bind(offset.max(0))
        .select_as()
        .await?;
    Ok((total.unwrap_or_default(), offers))
}

/// The lines in the order they were added.
pub async fn lines(id: i64) -> Result<Vec<Line>> {
    db::default_connection()?
        .query(concat!(
            "SELECT id, offer_id, property_id, hotel_name, hotel_stars::float8 AS hotel_stars, hotel_address, hotel_city,
                 country_code, image_url, room_name, board_type, board_name, refundability, cancel_deadline,
                 deadline_known, checkin, checkout, nights, occupancies, coalesce(room_indexes, '[]') AS room_indexes,
                 currency, base_amount::float8 AS base_amount, commission_percent::float8 AS commission_percent,
                 markup_mode, markup_value::float8 AS markup_value, position,
                 jsonb_build_object('net', base_amount, 'commission', commission, 'markup', markup,
                     'customer', customer) AS price
             FROM ",
            lines!(),
            " AS l WHERE offer_id = $1 ORDER BY position, id"
        ))
        .bind(id)
        .select_as()
        .await
}

pub async fn create(agency_id: i64, user_id: i64, title: &str, customer_name: &str, notes: &str) -> Result<i64> {
    let id = db::query!(
        "INSERT INTO own_portal.retail_offers (agency_id, user_id, title, customer_name, notes)
         VALUES ({agency_id}, {user_id}, {title}, {customer_name}, {notes}) RETURNING id"
    );
    let id = id.insert_returning_id().await?;
    id.ok_or_else(|| laravel::Error::msg("a new offer has no id"))
}

/// What is `None` stays as it is.
pub async fn update(id: i64, title: Option<&str>, customer_name: Option<&str>, notes: Option<&str>) -> Result<()> {
    db::query!(
        "UPDATE own_portal.retail_offers
         SET title = coalesce({title}, title), customer_name = coalesce({customer_name}, customer_name),
             notes = coalesce({notes}, notes), updated_at = now()
         WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(())
}

/// Removes an offer with its lines. What was sent stays in the journal of e-mails, without the offer.
pub async fn delete(id: i64) -> Result<()> {
    db::transaction(async |tx| {
        db::query!(
            tx,
            "UPDATE own_portal.retail_notifications SET offer_id = NULL WHERE offer_id = {id}"
        )
        .update()
        .await?;
        db::query!(tx, "DELETE FROM own_portal.retail_offers WHERE id = {id}")
            .delete()
            .await?;
        Ok(())
    })
    .await
}

/// A customer has got it.
pub async fn mark_sent(id: i64) -> Result<()> {
    db::query!(
        "UPDATE own_portal.retail_offers SET status = 'sent', last_sent_at = now(), updated_at = now() WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(())
}

/// The currency of an offer nobody else can add to until the transaction ends. `None` when it is gone.
pub async fn lock(tx: &mut Transaction<'_>, id: i64) -> Result<Option<String>> {
    db::query!(
        tx,
        "SELECT currency FROM own_portal.retail_offers WHERE id = {id} FOR UPDATE"
    )
    .scalar()
    .await
}

/// A rate that is about to become a line. The fields are those of [`Line`].
#[derive(Clone, Debug)]
pub struct NewLine {
    pub property_id: String,
    pub hotel_name: String,
    pub hotel_stars: f64,
    pub hotel_address: String,
    pub hotel_city: String,
    pub country_code: String,
    pub image_url: String,
    pub room_name: String,
    pub board_type: String,
    pub board_name: String,
    pub refundability: String,
    pub cancel_deadline: Option<Timestamp>,
    pub deadline_known: bool,
    pub checkin: Date,
    pub checkout: Date,
    pub nights: i64,
    /// JSON.
    pub occupancies: Box<RawValue>,
    pub room_indexes: Vec<u8>,
    pub currency: String,
    pub base_amount: f64,
}

/// Adds a line at the end of a [locked](lock) offer. `false` when the offer has the same rate at the same price already.
pub async fn add(tx: &mut Transaction<'_>, id: i64, line: &NewLine) -> Result<bool> {
    let NewLine {
        property_id,
        hotel_name,
        hotel_stars,
        hotel_address,
        hotel_city,
        country_code,
        image_url,
        room_name,
        board_type,
        board_name,
        refundability,
        cancel_deadline,
        deadline_known,
        checkin,
        checkout,
        nights,
        occupancies,
        room_indexes,
        currency,
        base_amount,
    } = line;
    let (stars, base) = (Money(*hotel_stars), Money(*base_amount));
    let occupancies = occupancies.get();
    let room_indexes = match &**room_indexes {
        [] => None,
        rooms => Some(json::to_raw(&rooms)?.get().to_owned()),
    };
    let added = db::query!(
        tx,
        "INSERT INTO own_portal.retail_offer_lines
             (offer_id, property_id, hotel_name, hotel_stars, hotel_address, hotel_city, country_code, image_url,
              room_name, board_type, board_name, refundability, cancel_deadline, deadline_known, checkin, checkout,
              nights, occupancies, room_indexes, currency, base_amount, position)
         SELECT {id}, {property_id}, {hotel_name}, {stars}::numeric, {hotel_address}, {hotel_city}, {country_code},
             {image_url}, {room_name}, {board_type}, {board_name}, {refundability}, {cancel_deadline}::timestamptz,
             {deadline_known}, {checkin}::date, {checkout}::date, {nights}::int, {occupancies}::text::jsonb,
             {room_indexes}::text::jsonb, {currency}, {base}::numeric,
             (SELECT coalesce(max(position), 0) + 1 FROM own_portal.retail_offer_lines WHERE offer_id = {id})
         WHERE NOT EXISTS (
             SELECT 1 FROM own_portal.retail_offer_lines
             WHERE offer_id = {id} AND property_id = {property_id} AND room_name = {room_name}
                 AND board_type = {board_type} AND refundability = {refundability} AND checkin = {checkin}::date
                 AND checkout = {checkout}::date AND occupancies = {occupancies}::text::jsonb
                 AND base_amount = {base}::numeric)"
    );
    Ok(added.insert().await?.rows_affected() > 0)
}

/// Writes down that a [locked](lock) offer has got lines, and returns how many it has now. The first ones give it their
/// currency.
pub async fn have_added(tx: &mut Transaction<'_>, id: i64, currency: &str) -> Result<i64> {
    let count = db::query!(
        tx,
        "UPDATE own_portal.retail_offers
         SET currency = CASE currency WHEN '' THEN {currency} ELSE currency END, updated_at = now()
         WHERE id = {id}
         RETURNING (SELECT count(*) FROM own_portal.retail_offer_lines WHERE offer_id = {id})"
    );
    Ok(count.scalar().await?.unwrap_or_default())
}

/// What an agent puts on top of a line.
#[derive(Clone, Debug, PartialEq)]
pub struct Terms {
    pub commission_percent: f64,
    pub markup_mode: String,
    pub markup_value: f64,
}

/// `false` when the offer has no such line.
pub async fn set_terms(id: i64, line_id: i64, terms: &Terms) -> Result<bool> {
    let Terms {
        commission_percent,
        markup_mode,
        markup_value,
    } = terms;
    let (percent, value) = (Money(*commission_percent), Money(*markup_value));
    let changed = db::query!(
        "WITH line AS (
             UPDATE own_portal.retail_offer_lines
             SET commission_percent = {percent}::numeric, markup_mode = {markup_mode}, markup_value = {value}::numeric
             WHERE offer_id = {id} AND id = {line_id} RETURNING offer_id)
         UPDATE own_portal.retail_offers SET updated_at = now() WHERE id IN (SELECT offer_id FROM line)"
    );
    Ok(changed.update().await? > 0)
}

/// `false` when the offer has no such line.
pub async fn delete_line(id: i64, line_id: i64) -> Result<bool> {
    let changed = db::query!(
        "WITH line AS (
             DELETE FROM own_portal.retail_offer_lines WHERE offer_id = {id} AND id = {line_id} RETURNING offer_id)
         UPDATE own_portal.retail_offers SET updated_at = now() WHERE id IN (SELECT offer_id FROM line)"
    );
    Ok(changed.update().await? > 0)
}

/// Takes every line of a hotel out of an offer. There may be none.
pub async fn delete_hotel(id: i64, property_id: &str) -> Result<()> {
    db::query!(
        "WITH line AS (
             DELETE FROM own_portal.retail_offer_lines WHERE offer_id = {id} AND property_id = {property_id}
             RETURNING offer_id)
         UPDATE own_portal.retail_offers SET updated_at = now() WHERE id IN (SELECT offer_id FROM line)"
    )
    .update()
    .await?;
    Ok(())
}
