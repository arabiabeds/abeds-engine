//! Credit checks and reservations shared with the running Go service.
//!
//! Both services lock in the same order, or the same credit can be spent twice or two bookings wait
//! for each other forever:
//!
//! 1. the client's advisory lock,
//! 2. the `clients` row,
//! 3. the `retail_agencies` rows, by id,
//! 4. the `client_retail_links` rows, last.
//!
//! This file takes the first and the third. The second and the fourth belong to whoever edits a
//! client or its link, who takes the first one before them.
//!
//! A client that buys through the API and owns a retail agency has one limit for both when their
//! link says `credit_source = 'client'`. The root agency's website bookings and the client's API
//! bookings then draw on the client's limit, and the root's own `credit_limit` is not read.
//!
//! That limit has a known gap, the same as in the Go service. A website booking paid by card puts more on the ledger than
//! it takes off, the margin, before the supplier has answered. An API booking can spend that meanwhile, and when the
//! website booking fails, the limit is overspent by it. No card can be paid with today. Before that changes, both services
//! have to count a card's money only once its booking is confirmed.
//!
//! What the caller does:
//!
//! - API booking: [`reserve_client`] and commit, ask the supplier, write the booking, [`release`].
//! - Website booking: [`hold_chain`], then the booking and its ledger rows in the same transaction.

use laravel::Result;
use laravel::db::{self, AssertSqlSafe, Transaction};
use serde::Serialize;

use crate::Money;

/// First key of `pg_advisory_xact_lock(int, int)`; the second is the client id. The Go service uses
/// the same number.
const CLIENT_CREDIT_LOCK: i32 = 0x0CC0_0001;

/// Absorbs the double arithmetic of amounts that have two decimals in the database. Only the retail
/// check has it; the client reservation compares exactly, like the Go service.
const TOLERANCE: f64 = 0.005;

// What an agency owes: the sum of its ledger. Negative when it paid in advance. Macros instead of
// constants, because `concat!` takes literals only and a statement must be static text.
macro_rules! retail_outstanding {
    ($agency:literal) => {
        concat!(
            "coalesce((SELECT sum(rlo.amount) FROM own_portal.retail_ledger rlo WHERE rlo.agency_id = ",
            $agency,
            "), 0)"
        )
    };
}

// One select for the money position, so the client check and the retail check cannot disagree.
//
// `booked_usd` leaves out CANCELLED bookings and cancelled rooms. It also leaves out BOOKING and
// FAILED: those rows are attempts, and one still under way is counted by its reservation. `web_usd`
// is the linked root agency's balance and is negative for a prepaid agency.
macro_rules! position {
    () => {
        concat!(
            "c.id AS client_id, c.status, c.credit_limit_usd::float8 AS limit_usd,
             coalesce((SELECT sum(p.amount_usd) FROM own_portal.client_payments p WHERE p.client_id = c.id), 0)::float8
                 AS paid_usd,
             (coalesce((SELECT sum(coalesce(b.sale_usd, b.total_amount)
                     - coalesce((SELECT sum(rc.sale_usd) FROM own_portal.booking_room_cancellations rc
                         WHERE rc.booking_id = b.booking_id AND rc.status = 'cancelled'), 0))
                 FROM own_portal.bookings b
                 WHERE b.client_id = c.api_key AND b.status NOT IN ('CANCELLED', 'BOOKING', 'FAILED')), 0)
              + coalesce((SELECT sum(r.amount_usd) FROM own_portal.client_credit_reservations r
                 WHERE r.client_id = c.id AND r.expires_at > now()), 0))::float8 AS booked_usd,
             coalesce((SELECT ",
            retail_outstanding!("crl.agency_id"),
            " FROM own_portal.client_retail_links crl
                 WHERE crl.client_id = c.id AND crl.credit_source = 'client'), 0)::float8 AS web_usd"
        )
    };
}

pub(crate) use {position, retail_outstanding};

/// The position of the client that shares its limit with the root agency `$1`.
macro_rules! position_of_root {
    () => {
        concat!(
            "SELECT ",
            position!(),
            " FROM own_portal.clients c
              JOIN own_portal.client_retail_links lk ON lk.client_id = c.id AND lk.credit_source = 'client'
              WHERE lk.agency_id = $1"
        )
    };
}

/// A client's money position, all in USD. `limit_usd` is `None` for a client without a limit, which
/// is not the same as a limit of zero.
#[derive(Clone, Debug, db::FromRow)]
pub struct ClientCredit {
    pub client_id: i64,
    pub status: String,
    pub limit_usd: Option<f64>,
    pub paid_usd: f64,
    pub booked_usd: f64,
    pub web_usd: f64,
}

impl ClientCredit {
    /// What is left to spend, or `None` without a limit.
    #[must_use]
    pub fn available_usd(&self) -> Option<f64> {
        self.limit_usd
            .map(|limit| limit + self.paid_usd - self.booked_usd - self.web_usd)
    }
}

/// What an agency can still spend, in its own credit currency.
///
/// A root that shares one limit with its API client is shown that limit: what the client has left, and as owed what
/// is gone of it.
#[derive(Clone, Debug, Serialize)]
pub struct AgencyCredit {
    pub agency_id: i64,
    pub credit_limit: f64,
    pub credit_currency: String,
    pub outstanding: f64,
    pub available: f64,
    /// The shared limit is none at all. The limit and what is left are zero then and mean nothing.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unlimited: bool,
}

/// The credit of an agency, or `None` when there is no such agency.
pub async fn of_agency(agency_id: i64) -> Result<Option<AgencyCredit>> {
    let credits = credits(agency_id, "WHERE a.id = $1").await?;
    Ok(credits.into_iter().next())
}

/// The credit of an agency and of all below it. Only the first can share its limit with a client.
pub async fn of_all_below(above: i64) -> Result<Vec<AgencyCredit>> {
    let below = "WHERE a.id IN (SELECT descendant_id FROM own_portal.retail_agency_closure WHERE ancestor_id = $1)";
    credits(above, below).await
}

/// `root` is the parameter of the condition, and the one of them that can have a client.
async fn credits(root: i64, which: &'static str) -> Result<Vec<AgencyCredit>> {
    #[derive(db::FromRow)]
    struct Own {
        id: i64,
        credit_limit: f64,
        credit_currency: String,
        outstanding: f64,
    }
    let connection = db::default_connection()?;
    let own = concat!(
        "SELECT a.id, a.credit_limit::float8 AS credit_limit, a.credit_currency, ",
        retail_outstanding!("a.id"),
        "::float8 AS outstanding FROM own_portal.retail_agencies a "
    );
    let own: Vec<Own> = connection
        .query(AssertSqlSafe(format!("{own}{which}")))
        .bind(root)
        .select_as()
        .await?;
    let shared: Option<ClientCredit> = connection.query(position_of_root!()).bind(root).select_one_as().await?;
    let credits = own.into_iter().map(|own| {
        let credit = AgencyCredit {
            agency_id: own.id,
            credit_limit: own.credit_limit,
            credit_currency: own.credit_currency,
            outstanding: own.outstanding,
            available: own.credit_limit - own.outstanding,
            unlimited: false,
        };
        match &shared {
            Some(shared) if own.id == root => credit.shared_with(shared),
            _ => credit,
        }
    });
    Ok(credits.collect())
}

impl AgencyCredit {
    fn shared_with(mut self, client: &ClientCredit) -> Self {
        let available = client.available_usd();
        self.unlimited = available.is_none();
        self.credit_limit = client.limit_usd.unwrap_or_default();
        self.available = available.unwrap_or_default();
        if let Some(available) = available {
            self.outstanding = self.credit_limit - available;
        }
        self
    }
}

/// The answer to a reservation. `UnknownClient` is no permission: the caller refuses the booking,
/// because nobody would owe for it.
#[derive(Debug)]
pub enum Reservation {
    /// `None` for a client without a limit: nothing to reserve.
    Granted(Option<i64>),
    Refused(ClientCredit),
    UnknownClient,
}

/// Check a client's credit and reserve `amount` as one serialised step per client.
///
/// Of two bookings at once the second waits for the lock and then sees the first one's reservation,
/// so both cannot pass a check only one of them fits. Commit before asking the supplier: the lock
/// lasts as long as the transaction.
///
/// The reservation counts as spent until it is released or `ttl_seconds` have passed, so a crash
/// between the check and the booking gives the credit back by itself.
pub async fn reserve_client(
    tx: &mut Transaction<'_>,
    api_key: &str,
    amount: f64,
    ttl_seconds: f64,
) -> Result<Reservation> {
    let client = db::query!(tx, "SELECT id FROM own_portal.clients WHERE api_key = {api_key}")
        .scalar::<i64>()
        .await?;
    let Some(client) = client else {
        return Ok(Reservation::UnknownClient);
    };
    lock_client(tx, client).await?;

    let credit: ClientCredit = tx
        .query(concat!(
            "SELECT ",
            position!(),
            " FROM own_portal.clients c WHERE c.id = $1"
        ))
        .bind(client)
        .select_one_as()
        .await?
        .expect("the client was just read");

    match credit.available_usd() {
        _ if credit.status == "suspended" => return Ok(Reservation::Refused(credit)),
        None => return Ok(Reservation::Granted(None)),
        Some(available) if available < amount => return Ok(Reservation::Refused(credit)),
        Some(_) => {}
    }

    let amount = Money(amount);
    let id = db::query!(
        tx,
        "INSERT INTO own_portal.client_credit_reservations (client_id, amount_usd, expires_at)
         VALUES ({client}, {amount}, now() + make_interval(secs => {ttl_seconds})) RETURNING id"
    )
    .insert_returning_id()
    .await?;
    Ok(Reservation::Granted(id))
}

/// Remove a reservation whose booking failed or now counts by itself. Removing one that is gone
/// already is no error.
pub async fn release(tx: &mut Transaction<'_>, reservation: i64) -> Result<()> {
    db::query!(
        tx,
        "DELETE FROM own_portal.client_credit_reservations WHERE id = {reservation}"
    )
    .delete()
    .await?;
    Ok(())
}

/// What a booking charges one level of the agency chain, in that agency's credit currency.
///
/// `currency` is what the amount was computed in. It is compared with the agency's row under the
/// lock, because the currency can change between pricing and booking.
#[derive(Clone, Debug)]
pub struct Charge {
    pub agency: i64,
    pub amount: f64,
    pub currency: String,
}

/// How a retail booking is paid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaidBy {
    Credit,
    Card,
}

/// Why a retail booking cannot be charged.
#[derive(Debug, PartialEq)]
pub enum Refusal {
    /// The first level, deepest first, whose limit the charge does not fit.
    CreditExceeded {
        agency: i64,
        available: f64,
    },
    /// The root's client link changed while the locks were taken; start over in a new transaction.
    LinkMoved,
    UnknownAgency(i64),
    CurrencyChanged(i64),
}

#[derive(db::FromRow)]
struct Limit {
    id: i64,
    credit_limit: f64,
    credit_currency: String,
}

/// Lock the chain (root first) and check that every charge fits. The locks last until the
/// transaction ends, so the caller writes the booking and its ledger rows in the same one. What is
/// paid by card needs no limit: the payment takes away again what every level is charged.
///
/// The outer error is a failed statement, the inner one a refusal. [`Refusal::LinkMoved`] asks for
/// a new transaction: the client's lock was taken for another client than the one linked now, and
/// taking the right one at this point would be out of order.
pub async fn hold_chain(tx: &mut Transaction<'_>, chain: &[Charge], paid_by: PaidBy) -> Result<Result<(), Refusal>> {
    let Some(root) = chain.first().map(|charge| charge.agency) else {
        return Ok(Ok(()));
    };

    // The client's lock comes before the agency rows, so read the link without a lock and confirm
    // it once everything is locked.
    let linked = db::query!(
        tx,
        "SELECT client_id FROM own_portal.client_retail_links WHERE agency_id = {root} AND credit_source = 'client'"
    )
    .scalar::<i64>()
    .await?;
    if let Some(client) = linked {
        lock_client(tx, client).await?;
    }

    // By id, whatever the order of the chain: two bookings that share ancestors would otherwise
    // lock them in opposite orders and deadlock.
    let agencies: Vec<i64> = chain.iter().map(|charge| charge.agency).collect();
    let limits: Vec<Limit> = db::query!(
        tx,
        "SELECT id, credit_limit::float8 AS credit_limit, credit_currency FROM own_portal.retail_agencies
         WHERE id IN ({...agencies}) ORDER BY id FOR UPDATE"
    )
    .select_as()
    .await?;

    let position: Option<ClientCredit> = tx.query(position_of_root!()).bind(root).select_one_as().await?;
    if position.as_ref().map(|position| position.client_id) != linked {
        return Ok(Err(Refusal::LinkMoved));
    }

    let mut levels = Vec::with_capacity(chain.len());
    for charge in chain {
        match limits.iter().find(|limit| limit.id == charge.agency) {
            None => return Ok(Err(Refusal::UnknownAgency(charge.agency))),
            Some(limit) if limit.credit_currency != charge.currency => {
                return Ok(Err(Refusal::CurrencyChanged(charge.agency)));
            }
            Some(limit) => levels.push((charge, limit.credit_limit)),
        }
    }

    if paid_by == PaidBy::Card {
        return Ok(Ok(()));
    }

    // Deepest first, so an agent hears about its own limit before an ancestor's.
    for (depth, (charge, limit)) in levels.into_iter().enumerate().rev() {
        let available = match &position {
            // Depth 0 is the root. A linked root spends its client's limit, and a client that is
            // not active has none left, not even when it has no limit.
            Some(position) if depth == 0 && position.status != "active" => Some(0.0),
            Some(position) if depth == 0 => position.available_usd(),
            _ => Some(limit - outstanding(tx, charge.agency).await?),
        };
        if let Some(available) = available
            && charge.amount > available + TOLERANCE
        {
            return Ok(Err(Refusal::CreditExceeded {
                agency: charge.agency,
                available,
            }));
        }
    }
    Ok(Ok(()))
}

/// What the agency owes, in its own credit currency.
async fn outstanding(tx: &mut Transaction<'_>, agency: i64) -> Result<f64> {
    let owed = tx
        .query(concat!("SELECT ", retail_outstanding!("$1"), "::float8"))
        .bind(agency)
        .scalar::<f64>()
        .await?;
    Ok(owed.unwrap_or_default())
}

/// Waits for the client's lock and holds it until the transaction ends, so there is no unlock.
pub(crate) async fn lock_client(tx: &mut Transaction<'_>, client: i64) -> Result<()> {
    db::query!(tx, "SELECT pg_advisory_xact_lock({CLIENT_CREDIT_LOCK}, {client}::int)")
        .statement()
        .await?;
    Ok(())
}
