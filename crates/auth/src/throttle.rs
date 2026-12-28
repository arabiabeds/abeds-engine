//! Slows down password guessing: one count per address and sign-in form, kept in memory.
//!
//! After eight failures an address waits until fifteen minutes have passed since the last one.
//! Portal and retail own a [`Throttle`] each, so guessing on one form does not lock people out of
//! the other. The counts are this process's own and a restart clears them.
//!
//! A form calls [`check`](Throttle::check), then [`failed`](Throttle::failed) or
//! [`succeeded`](Throttle::succeeded).

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use abeds_foundation::error::{ApiError, Code};
use jiff::{SignedDuration, Timestamp};

const MAX_FAILURES: u32 = 8;
const LOCKOUT: SignedDuration = SignedDuration::from_mins(15);

/// The failures of one sign-in form, by the address they came from.
#[derive(Debug, Default)]
pub struct Throttle(Mutex<HashMap<String, Failures>>);

/// `until` moves with every failure and is also when the count is forgotten.
#[derive(Debug)]
struct Failures {
    count: u32,
    until: Timestamp,
}

/// Why nobody was signed in.
#[derive(Debug, PartialEq, Eq)]
pub enum SignInRefused {
    /// Too many failures; the seconds go into `Retry-After` and are the ones in the message.
    Throttled { retry_after: i64 },
    /// One answer for every other reason (unknown, disabled, wrong password), so that it tells
    /// nobody which accounts exist.
    Credentials,
}

impl SignInRefused {
    /// `credentials` is the form's own wording for a refused pair.
    #[must_use]
    pub fn to_error(&self, credentials: &str) -> ApiError {
        match self {
            Self::Throttled { retry_after } => ApiError::new(
                Code::RateLimited,
                format!("too many failed sign-in attempts; try again in {retry_after} seconds"),
            ),
            Self::Credentials => ApiError::unauthorized(credentials),
        }
    }
}

impl Throttle {
    /// Ask before looking at the password. An attempt that is refused here does not count, so
    /// trying again does not extend the wait.
    pub fn check(&self, address: &str, now: Timestamp) -> Result<(), SignInRefused> {
        match self.lock().get(address) {
            Some(failures) if failures.count >= MAX_FAILURES && now <= failures.until => {
                Err(SignInRefused::Throttled {
                    retry_after: failures.until.duration_since(now).as_secs() + 1,
                })
            }
            _ => Ok(()),
        }
    }

    /// Counts a failure and starts the wait again. It also drops every address whose time is over,
    /// which keeps the map from growing with each address that ever mistyped.
    pub fn failed(&self, address: &str, now: Timestamp) {
        let mut addresses = self.lock();
        addresses.retain(|_, failures| now <= failures.until);

        let failures = addresses
            .entry(address.to_owned())
            .or_insert(Failures { count: 0, until: now });
        failures.count += 1;
        failures.until = now + LOCKOUT;
    }

    pub fn succeeded(&self, address: &str) {
        self.lock().remove(address);
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Failures>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ninth_attempt_waits_out_the_lockout() {
        let throttle = Throttle::default();
        let start = Timestamp::UNIX_EPOCH;
        for _ in 0..8 {
            assert_eq!(throttle.check("a", start), Ok(()));
            throttle.failed("a", start);
        }
        assert_eq!(
            throttle.check("a", start),
            Err(SignInRefused::Throttled { retry_after: 901 })
        );
        assert_eq!(throttle.check("b", start), Ok(()));
        assert_eq!(
            throttle.check("a", start + LOCKOUT + SignedDuration::from_nanos(1)),
            Ok(())
        );

        throttle.succeeded("a");
        assert_eq!(throttle.check("a", start), Ok(()));
    }

    #[test]
    fn a_later_failure_starts_a_new_count() {
        let throttle = Throttle::default();
        let start = Timestamp::UNIX_EPOCH;
        for _ in 0..8 {
            throttle.failed("a", start);
        }
        let later = start + LOCKOUT + SignedDuration::from_secs(1);
        throttle.failed("a", later);
        assert_eq!(throttle.check("a", later), Ok(()));
    }
}
