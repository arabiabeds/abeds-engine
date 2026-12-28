//! The credit of a client, reserved while the supplier is asked.
//!
//! Between the check and the stored booking lies a call that can take a minute. Without a reservation
//! two bookings could spend the same credit in that time.

use abeds_db::credit::{self, ClientCredit, Reservation};
use abeds_foundation::error::{ApiError, Code};
use laravel::db;

use crate::Buyer;
use crate::failure::Failure;

/// Longer than any create. What is left of a crashed one comes back by itself.
const LASTS_SECONDS: f64 = 30.0 * 60.0;

/// Checks that the client can pay `usd` and sets it aside. `None` when nothing has to be given back:
/// the portal has no limit, and neither has every client. An agency has paid in the retail ledger.
pub(crate) async fn reserve(buyer: &Buyer, usd: f64) -> Result<Option<i64>, ApiError> {
    let Some(client_id) = buyer.client_id.as_ref().filter(|_| !buyer.is_agency) else {
        return Ok(None);
    };
    let reservation = db::transaction(async |tx| credit::reserve_client(tx, client_id, usd, LASTS_SECONDS).await);
    match reservation.await.map_err(Failure::from)? {
        Reservation::Granted(id) => Ok(id),
        Reservation::Refused(credit) => Err(refusal(&credit, usd)),
        Reservation::UnknownClient => Err(ApiError::new(
            Code::RuleViolation,
            "this API key has no client account; contact ArabiaBeds to enable live booking",
        )),
    }
}

/// Gives a reservation back. Failing to only means that the credit is blocked until it runs out.
pub(crate) async fn give_back(reservation: i64) {
    let released = db::transaction(async |tx| credit::release(tx, reservation).await);
    if let Err(error) = released.await {
        tracing::error!(%error, reservation, "reserved credit was not given back; it comes back by itself");
    }
}

fn refusal(credit: &ClientCredit, usd: f64) -> ApiError {
    if credit.status == "suspended" {
        let message = "this account is suspended; contact ArabiaBeds to reactivate it";
        return ApiError::new(Code::RuleViolation, message);
    }
    let message = "credit limit reached: this account has no remaining credit for this booking";
    ApiError::new(Code::RuleViolation, message)
        .with_detail("credit_limit_usd", &credit.limit_usd)
        .with_detail("credit_available_usd", &credit.available_usd())
        .with_detail("booking_amount_usd", &usd)
}
