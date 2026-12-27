//! What a create is answered that was sent before.
//!
//! A client that got no answer sends its create again. It must not book twice, and it has to learn what
//! became of the first one. Two things tell that a create is a repeated one: the client's own reference
//! and the token, which books once.
//!
//! | The first create | The answer |
//! | --- | --- |
//! | made a booking | that booking, marked as a replay |
//! | is still under way | 409, with the seconds after which to ask again |
//! | failed | the offer is gone; a new quote is needed |

use abeds_db::bookings::{self, Booking};
use abeds_db::creates;
use abeds_db::holds::{self, Usage};
use abeds_foundation::error::ApiError;
use jiff::{SignedDuration, Timestamp};
use std::time::Instant;

use crate::failure::Failure;
use crate::{BookingService, Buyer, Created};

/// While the create is running.
pub(crate) const RUNNING_RETRY: SignedDuration = SignedDuration::from_secs(5);
/// The first answer when the outcome is unknown and looked up.
pub(crate) const UNKNOWN_RETRY: SignedDuration = SignedDuration::from_secs(120);
const AMBIGUOUS_RETRY: SignedDuration = SignedDuration::from_secs(60);

/// No create runs longer. A hold that was claimed earlier belongs to one that never ended.
pub(crate) const LONGEST_CREATE: SignedDuration = SignedDuration::from_mins(10);

/// The lookups of an unknown outcome: the first is made by the supplier's library itself, these two
/// follow. After the last one the client has its answer.
pub(crate) const SECOND_LOOKUP: SignedDuration = SignedDuration::from_secs(45);
pub(crate) const LAST_LOOKUP: SignedDuration = SignedDuration::from_secs(95);
/// How long a create can take before its answer is unknown, as the lookup of one that never came back
/// assumes it: two calls of 30 seconds, and a margin.
const CREATE_AND_LOOKUP: SignedDuration = SignedDuration::from_secs(65);
/// What the supplier does not have after this time does not exist.
pub(crate) const DECISIVE_AFTER: SignedDuration = SignedDuration::from_secs(90);

/// When the outcome of a create is looked up if the process that made it has died.
pub(crate) fn pick_up_at(now: Timestamp) -> Timestamp {
    now + CREATE_AND_LOOKUP + DECISIVE_AFTER
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum HoldState {
    Open,
    /// The itinerary it became.
    Booked(String),
    Running {
        retry_after: SignedDuration,
    },
    Spent,
}

impl HoldState {
    fn of(usage: Usage, now: Timestamp) -> Self {
        if usage.consumed_at.is_some() {
            return usage.itinerary_id.map_or(Self::Spent, Self::Booked);
        }
        let Some(claimed_at) = usage.claimed_at else {
            return Self::Open;
        };
        let age = now.duration_since(claimed_at);
        let retry_after = if usage.confirming.is_some() {
            match usage.unknown_since {
                None if age < CREATE_AND_LOOKUP => RUNNING_RETRY,
                unknown_since => until_known(unknown_since, usage.next_look_at, now),
            }
        } else if usage.has_failed {
            return Self::Spent;
        } else if usage.is_ambiguous {
            AMBIGUOUS_RETRY
        } else if age < LONGEST_CREATE {
            RUNNING_RETRY
        } else {
            return Self::Spent;
        };
        Self::Running { retry_after }
    }
}

/// When to ask again for an outcome that is looked up: shortly after the last lookup.
fn until_known(unknown_since: Option<Timestamp>, next_look_at: Option<Timestamp>, now: Timestamp) -> SignedDuration {
    let last_look = unknown_since.map(|at| at + LAST_LOOKUP).or(next_look_at);
    last_look.map_or(UNKNOWN_RETRY, |at| {
        (at.duration_since(now) + SignedDuration::from_secs(10)).max(SignedDuration::from_secs(5))
    })
}

impl BookingService {
    /// The booking the client already made under this reference. Only an API key has references of its
    /// own; the portal acts for everybody.
    pub(crate) async fn made_under(
        &self,
        buyer: &Buyer,
        reference: Option<&str>,
        started: Instant,
    ) -> Result<Option<Created>, ApiError> {
        let (Some(client_id), Some(reference)) = (&buyer.client_id, reference) else {
            return Ok(None);
        };
        let booking = bookings::find_by_reference(client_id, reference).await;
        let Some(booking) = booking.map_err(Failure::from)? else {
            return Ok(None);
        };
        if booking.status != "BOOKING" {
            return Ok(Some(Created::replay(booking, started)));
        }
        let lookup = creates::lookup_of(&booking.booking_id).await.map_err(Failure::from)?;
        let retry_after = match lookup.filter(|lookup| lookup.unknown_since.is_some()) {
            Some(lookup) => until_known(lookup.unknown_since, lookup.next_look_at, (self.clock)()),
            None => RUNNING_RETRY,
        };
        Err(Failure::Running { retry_after }.into())
    }

    /// The booking the token already made. `None` when the token is still good, or when the client never
    /// had it.
    pub(crate) async fn made_of(
        &self,
        buyer: &Buyer,
        token: &str,
        started: Instant,
    ) -> Result<Option<Created>, ApiError> {
        let usage = holds::usage(token, &buyer.tenant).await.map_err(Failure::from)?;
        let Some(usage) = usage else {
            return Ok(None);
        };
        match HoldState::of(usage, (self.clock)()) {
            HoldState::Open => Ok(None),
            HoldState::Running { retry_after } => Err(Failure::Running { retry_after }.into()),
            HoldState::Spent => Err(Failure::OfferUnavailable.into()),
            HoldState::Booked(itinerary_id) => {
                let booking = self.stored(&itinerary_id, buyer).await?;
                Ok(Some(Created::replay(booking, started)))
            }
        }
    }

    async fn stored(&self, itinerary_id: &str, buyer: &Buyer) -> Result<Booking, Failure> {
        let booking = bookings::find(itinerary_id, buyer.client_id.as_deref()).await?;
        booking.ok_or(Failure::OfferUnavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: i64) -> Option<Timestamp> {
        Some(Timestamp::from_second(seconds).unwrap())
    }

    fn state(usage: Usage, now: i64) -> HoldState {
        HoldState::of(usage, at(now).unwrap())
    }

    fn running(seconds: i64) -> HoldState {
        HoldState::Running {
            retry_after: SignedDuration::from_secs(seconds),
        }
    }

    #[test]
    fn a_hold_is_open_until_it_is_claimed() {
        assert_eq!(state(Usage::default(), 0), HoldState::Open);
        let claimed = Usage {
            claimed_at: at(1000),
            ..Default::default()
        };
        assert_eq!(state(claimed.clone(), 1000), running(5));
        assert_eq!(state(claimed.clone(), 1599), running(5));
        assert_eq!(state(claimed, 1600), HoldState::Spent);
    }

    #[test]
    fn a_used_hold_names_its_booking() {
        let used = Usage {
            claimed_at: at(1),
            consumed_at: at(2),
            itinerary_id: Some("10".into()),
            has_failed: true,
            ..Default::default()
        };
        assert_eq!(state(used.clone(), 3), HoldState::Booked("10".into()));
        let nameless = Usage {
            itinerary_id: None,
            ..used
        };
        assert_eq!(state(nameless, 3), HoldState::Spent);
    }

    #[test]
    fn a_failed_create_spends_the_hold() {
        let failed = Usage {
            claimed_at: at(1000),
            has_failed: true,
            is_ambiguous: true,
            ..Default::default()
        };
        assert_eq!(state(failed.clone(), 1001), HoldState::Spent);
        let old = Usage {
            has_failed: false,
            ..failed
        };
        assert_eq!(state(old, 99_999), running(60));
    }

    #[test]
    fn an_unknown_outcome_is_worth_waiting_for() {
        let asked = Usage {
            claimed_at: at(1000),
            confirming: Some("10".into()),
            next_look_at: at(1155),
            // The attempt that is looked up counts, whatever else was tried.
            has_failed: true,
            ..Default::default()
        };
        assert_eq!(state(asked.clone(), 1064), running(5));
        assert_eq!(state(asked.clone(), 1065), running(100));
        assert_eq!(state(asked.clone(), 9999), running(5));
        let unknown = Usage {
            unknown_since: at(1010),
            next_look_at: at(1055),
            ..asked
        };
        assert_eq!(state(unknown.clone(), 1010), running(105));
        assert_eq!(state(unknown, 1111), running(5));
        assert_eq!(until_known(None, None, at(0).unwrap()), UNKNOWN_RETRY);
    }
}
