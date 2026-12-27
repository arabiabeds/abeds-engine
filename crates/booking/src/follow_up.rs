//! Finishes what no request finishes: attempts whose outcome nobody knows, and changes that wait for a hotel.
//!
//! ```text
//! follow_up_open     every few seconds   creates whose answer never came: they can still be the booking
//! follow_up_failed   every minute        creates the client was told have failed: does the supplier have one?
//! settle_changes     every minute        the old booking of a change, once the new one is confirmed
//! ```
//!
//! Every step reads the database again and claims what it takes up, so it does not matter how many servers do
//! this, or that one dies in the middle. Nothing here books a second time, and nothing is cancelled at a
//! supplier except the old booking of a change that the client asked for.

mod changes;
mod failed;
mod open;

use abeds_db::follow_ups::{self, Unsettled};
use abeds_supplier::{self as supplier, Reference, Snapshot};
use laravel::db;

use crate::BookingService;
use crate::live::judge;

/// So many attempts are taken up at a time. They are asked about all at once, so a claim has to last for one
/// lookup only.
const BATCH: i64 = 25;

/// Why there is no answer about an attempt.
#[derive(Debug, thiserror::Error)]
enum NoAnswer {
    #[error("the create left no reference to retrieve it by")]
    NoReference,
    #[error("supplier {0} is not configured")]
    NotConnected(String),
    #[error(transparent)]
    Failed(#[from] supplier::Error),
}

impl BookingService {
    /// Asks the supplier what it has for an attempt, and notes that. `None` in the answer is no booking.
    async fn look_up(&self, attempt: &Unsettled) -> Result<Option<Snapshot>, NoAnswer> {
        if attempt.reference_id.is_none() && attempt.sealed_state.is_empty() {
            return Err(NoAnswer::NoReference);
        }
        let setup = self.search.setup();
        let supplier =
            setup
                .connections
                .for_booking(attempt.organization_id, &attempt.supplier_code, attempt.account_id);
        let supplier = supplier.ok_or_else(|| NoAnswer::NotConnected(attempt.supplier_code.clone()))?;
        let state = match &*attempt.sealed_state {
            [] => Vec::new(),
            sealed => self.open_state(sealed, &attempt.booking_id),
        };
        let reference = Reference {
            id: attempt.reference_id.clone(),
            lookup_key: attempt.lookup_key.clone(),
            state,
        };
        let mut answer = supplier.retrieve(&reference).await;
        // A supplier that names no reference means the one it was asked by.
        if let Ok(Some(found)) = &mut answer
            && found.reference.id.is_none()
            && found.reference.state.is_empty()
        {
            found.reference = reference;
        }
        let word = answer
            .as_ref()
            .map_or("failed", |snapshot| judge(snapshot.as_ref()).0.as_str());
        if let Err(error) = db::transaction(async |tx| follow_ups::note_lookup(tx, attempt, word).await).await {
            tracing::error!(%error, booking_id = attempt.booking_id, "a lookup is missing in the audit trail");
        }
        Ok(answer?)
    }
}
