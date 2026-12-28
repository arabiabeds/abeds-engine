//! `own_portal.live_offer_holds`: the prices a client can book.
//!
//! ```text
//! quote -> hold (free) -> claimed by one create -> consumed by its booking
//!                                              └-> free again, when nothing was sent to the supplier
//! ```
//!
//! The client holds a token, the table only its SHA-256: whoever reads the table cannot book with what
//! is in it. The supplier's state is stored sealed.
//!
//! The Go service books holds that were made here and the other way round, so the columns and the JSON
//! documents follow it.

use abeds_foundation::json;
use jiff::Timestamp;
use jiff::civil::Date;
use laravel::Result;
use laravel::db::{self, Transaction};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::Money;
use crate::booking_room::BookingRoom;

/// The key a sealed state was sealed with. There has been one so far.
pub(crate) const STATE_KEY_VERSION: i16 = 1;

/// A price a supplier has confirmed.
#[derive(Clone, Debug)]
pub struct NewHold<'a> {
    pub organization_id: i64,
    pub token: &'a str,
    /// The tenant that quoted, and the only one that can book.
    pub client_id: &'a str,
    pub supplier_id: i64,
    pub supplier_code: &'a str,
    /// The supplier account the price comes from; `None` is the main one.
    pub account_id: Option<i64>,
    pub hotel_id: &'a str,
    /// The supplier's property, and the room and rate that price the first requested room.
    pub property_id: &'a str,
    pub room_id: &'a str,
    pub rate_id: &'a str,
    pub checkin: Date,
    pub checkout: Date,
    pub party: Party,
    pub currency: &'a str,
    /// What the client is charged.
    pub total: f64,
    /// What the search showed and what the supplier asked for when it confirmed the price. The
    /// difference to `total` is ours.
    pub searched_total: Option<f64>,
    pub supplier_total: f64,
    pub refundable: bool,
    pub cancellation_policy: &'a str,
    /// `instant` or `on_request`.
    pub confirmation: &'a str,
    /// What the supplier needs to book, sealed.
    pub sealed_state: Vec<u8>,
    pub expires_at: Timestamp,
    /// The session log the quote was recorded in; the booking continues it.
    pub session_id: Option<&'a str>,
    /// One per requested room, in their order.
    pub rooms: &'a [BookingRoom],
}

/// Who the hold is for, as the column `occupancy` keeps it.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(from = "StoredParty")]
pub struct Party {
    /// The adults the price was asked for. For a hold that adds up offers of single rooms it is those
    /// of the first room.
    #[serde(rename = "total")]
    pub adults: u32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rooms: Vec<PartyRoom>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct PartyRoom {
    pub adults: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children_ages: Vec<u32>,
}

/// Holds from before there were several rooms have only the number.
#[derive(Deserialize)]
#[serde(untagged)]
enum StoredParty {
    Rooms {
        total: u32,
        #[serde(default)]
        rooms: Vec<PartyRoom>,
    },
    Adults(u32),
}

impl From<StoredParty> for Party {
    fn from(stored: StoredParty) -> Self {
        let (adults, rooms) = match stored {
            StoredParty::Rooms { total, rooms } => (total, rooms),
            StoredParty::Adults(adults) => (adults, Vec::new()),
        };
        Self { adults, rooms }
    }
}

impl Party {
    /// The requested rooms. A party that names none is one room.
    #[must_use]
    pub fn room_count(&self) -> usize {
        self.rooms.len().max(1)
    }
}

/// A hold as a booking reads it. The fields mean what they mean in [`NewHold`].
#[derive(Clone, Debug, PartialEq, db::FromRow)]
pub struct Hold {
    pub id: i64,
    pub organization_id: i64,
    pub supplier_id: i64,
    pub supplier_code: String,
    pub account_id: Option<i64>,
    pub hotel_id: String,
    pub property_id: String,
    pub room_id: String,
    pub rate_id: String,
    pub checkin: Date,
    pub checkout: Date,
    #[db(json)]
    pub party: Party,
    pub currency: String,
    pub total: f64,
    /// Older holds have no record of these two.
    pub searched_total: Option<f64>,
    pub supplier_total: Option<f64>,
    pub refundable: bool,
    pub confirmation: String,
    pub sealed_state: Vec<u8>,
    pub expires_at: Timestamp,
    pub session_id: Option<String>,
    #[db(json)]
    pub rooms: Vec<BookingRoom>,
}

/// The answer to a [`claim`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Claim {
    Taken,
    Expired,
    /// Another create has it, or had it.
    Occupied,
}

/// What became of a hold.
#[derive(Clone, Debug, Default, PartialEq, db::FromRow)]
pub struct Usage {
    pub claimed_at: Option<Timestamp>,
    pub consumed_at: Option<Timestamp>,
    /// The booking that a create made of it.
    pub itinerary_id: Option<String>,
    pub has_failed: bool,
    /// The outcome of a create was never found out. Only rows from before a failed create was written
    /// down as one have this without `has_failed`.
    pub is_ambiguous: bool,
    /// The attempt whose outcome is being looked up at the supplier right now.
    pub confirming: Option<String>,
    pub unknown_since: Option<Timestamp>,
    pub next_look_at: Option<Timestamp>,
}

/// Writes a hold and returns its id.
///
/// `None` when the account is not one of the supplier: such a hold would be booked under another
/// contract than the one that priced it.
pub async fn create(tx: &mut Transaction<'_>, hold: &NewHold<'_>) -> Result<Option<i64>> {
    let NewHold {
        organization_id,
        client_id,
        supplier_id,
        supplier_code,
        account_id,
        hotel_id,
        property_id,
        room_id,
        rate_id,
        checkin,
        checkout,
        currency,
        refundable,
        confirmation,
        ref sealed_state,
        expires_at,
        session_id,
        ..
    } = *hold;
    if let Some(account) = account_id {
        let owner = db::query!(
            tx,
            "SELECT supplier_id FROM own_portal.supplier_accounts WHERE id = {account}"
        )
        .scalar::<i64>()
        .await?;
        if owner != Some(supplier_id) {
            return Ok(None);
        }
    }

    let token_hash = token_hash(hold.token);
    let party = document(&hold.party)?;
    let policy = document(&hold.cancellation_policy)?;
    let rooms = document(&hold.rooms)?;
    let total = Money(hold.total);
    let searched_total = Money(hold.searched_total.unwrap_or_default());
    let supplier_total = Money(hold.supplier_total);
    db::query!(
        tx,
        "INSERT INTO own_portal.live_offer_holds (
             organization_id, token_hash, client_id, supplier_id, supplier_code, supplier_account_id,
             canonical_hotel_id, property_id, room_id, rate_id, checkin_date, checkout_date, occupancy,
             currency, total_amount, searched_total_amount, supplier_total_amount, refundable,
             cancellation_policy, confirmation, supplier_context, context_key_version, expires_at,
             session_id, selection)
         VALUES (
             {organization_id}, {token_hash}, {client_id}, {supplier_id}, {supplier_code}, {account_id},
             {hotel_id}, {property_id}, {room_id}, {rate_id}, {checkin}, {checkout}, {party}::text::jsonb,
             {currency}, {total}, nullif({searched_total}::numeric, 0), nullif({supplier_total}::numeric, 0),
             {refundable},
             {policy}::text::jsonb, {confirmation}, {sealed_state}, {STATE_KEY_VERSION}, {expires_at},
             {session_id}, {rooms}::text::jsonb)
         RETURNING id"
    )
    .insert_returning_id()
    .await
}

/// The hold with this token, if the client can still book it. Somebody else's is not found.
pub async fn find(token: &str, client_id: &str) -> Result<Option<Hold>> {
    let token_hash = token_hash(token);
    db::query!(
        "SELECT id, organization_id, supplier_id, supplier_code, supplier_account_id AS account_id,
                canonical_hotel_id AS hotel_id, property_id, room_id, rate_id, checkin_date AS checkin,
                checkout_date AS checkout, occupancy AS party, currency, total_amount::float8 AS total,
                searched_total_amount::float8 AS searched_total,
                supplier_total_amount::float8 AS supplier_total, refundable,
                coalesce(confirmation, '') AS confirmation, supplier_context AS sealed_state, expires_at,
                session_id, coalesce(selection, '[]') AS rooms
         FROM own_portal.live_offer_holds
         WHERE token_hash = {token_hash} AND client_id = {client_id}
           AND consumed_at IS NULL AND expires_at > now()"
    )
    .select_one_as()
    .await
}

/// Takes the hold for one create. Two at once wait for each other here, and the second finds it
/// occupied. Commit before the supplier is asked.
pub async fn claim(tx: &mut Transaction<'_>, id: i64) -> Result<Claim> {
    #[derive(db::FromRow)]
    struct State {
        is_occupied: bool,
        is_expired: bool,
    }
    let state: Option<State> = db::query!(
        tx,
        "SELECT claimed_at IS NOT NULL OR consumed_at IS NOT NULL AS is_occupied,
                expires_at <= clock_timestamp() AS is_expired
         FROM own_portal.live_offer_holds WHERE id = {id} FOR UPDATE"
    )
    .select_one_as()
    .await?;
    match state {
        Some(state) if state.is_occupied => return Ok(Claim::Occupied),
        Some(state) if !state.is_expired => {}
        _ => return Ok(Claim::Expired),
    }
    db::query!(
        tx,
        "UPDATE own_portal.live_offer_holds SET claimed_at = now() WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(Claim::Taken)
}

/// Gives a claimed hold back. Only before anything was sent to the supplier: after that the hold is
/// spent, whatever came of it.
pub async fn release(tx: &mut Transaction<'_>, id: i64) -> Result<()> {
    db::query!(
        tx,
        "UPDATE own_portal.live_offer_holds SET claimed_at = NULL WHERE id = {id} AND consumed_at IS NULL"
    )
    .update()
    .await?;
    Ok(())
}

/// What became of the client's hold, or `None` when it never had one with this token.
pub async fn usage(token: &str, client_id: &str) -> Result<Option<Usage>> {
    let token_hash = token_hash(token);
    db::query!(
        "SELECT h.claimed_at, h.consumed_at,
                (SELECT b.itinerary_id
                 FROM own_portal.commerce_attempts a JOIN own_portal.bookings b ON b.booking_id = a.booking_id
                 WHERE a.hold_id = h.id AND a.operation = 'create' AND a.status = 'success'
                 ORDER BY a.created_at DESC LIMIT 1) AS itinerary_id,
                EXISTS (SELECT 1 FROM own_portal.commerce_attempts a
                        WHERE a.hold_id = h.id AND (a.operation = 'compensate_cancel'
                              OR (a.operation = 'create' AND a.status <> 'success'))) AS has_failed,
                EXISTS (SELECT 1 FROM own_portal.commerce_attempts a
                        WHERE a.hold_id = h.id AND a.status = 'ambiguous') AS is_ambiguous,
                c.itinerary_id AS confirming, c.create_unknown_at AS unknown_since,
                c.supplier_check_next_at AS next_look_at
         FROM own_portal.live_offer_holds h
         LEFT JOIN LATERAL (
             SELECT b.itinerary_id, b.create_unknown_at, b.supplier_check_next_at
             FROM own_portal.bookings b
             WHERE b.create_hold_id = h.id AND b.status = 'BOOKING' AND b.supplier_check = 'confirming'
             LIMIT 1) c ON TRUE
         WHERE h.token_hash = {token_hash} AND h.client_id = {client_id}"
    )
    .select_one_as()
    .await
}

/// What the table keeps of a token.
fn token_hash(token: &str) -> Vec<u8> {
    Sha256::digest(token).to_vec()
}

fn document(value: &impl Serialize) -> Result<String> {
    Ok(json::to_raw(value)?.get().to_owned())
}
