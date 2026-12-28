//! The stay a client names: the checks a quote and a booking share.

use abeds_foundation::error::ApiError;
use abeds_search::normalize_currency;
use abeds_search::request::{MAX_NIGHTS, calendar_day, check_checkin};
use abeds_search::sandbox::DEFAULT_CURRENCY;
use jiff::Timestamp;
use jiff::civil::Date;

/// The currencies a client can ask for. Prices are only shown in them; a booking stays in the
/// supplier's own.
const CURRENCIES: [&str; 24] = [
    "USD", "EUR", "GBP", "AED", "SAR", "QAR", "KWD", "BHD", "OMR", "EGP", "JOD", "TRY", "CHF", "CAD", "AUD", "JPY",
    "INR", "ZAR", "CNY", "SEK", "NOK", "DKK", "PLN", "RUB",
];

/// A stay as it came in a request.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Named<'a> {
    pub property_id: &'a str,
    pub room_id: &'a str,
    pub rate_id: &'a str,
    pub checkin: &'a str,
    pub checkout: &'a str,
    pub occupancy: i64,
    pub currency: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stay {
    pub checkin: Date,
    pub checkout: Date,
    pub nights: u32,
    /// In upper case.
    pub currency: String,
}

impl Named<'_> {
    /// Refuses the first thing that is wrong, always in the same order, so that a client that corrects
    /// one mistake after the other gets through.
    pub fn check(&self, now: Timestamp) -> Result<Stay, ApiError> {
        for (field, value) in [
            ("property_id", self.property_id),
            ("room_id", self.room_id),
            ("rate_id", self.rate_id),
        ] {
            if value.trim().is_empty() {
                return Err(invalid(field, format!("{field} is required")));
            }
        }
        for (field, value) in [("checkin", self.checkin), ("checkout", self.checkout)] {
            if value.trim().is_empty() {
                return Err(invalid(field, format!("{field} is required (YYYY-MM-DD)")));
            }
        }
        let date = |field: &str, value: &str| {
            calendar_day(value).ok_or_else(|| invalid(field, format!("{field} must be YYYY-MM-DD")))
        };
        let checkin = date("checkin", self.checkin)?;
        let checkout = date("checkout", self.checkout)?;
        if checkout <= checkin {
            return Err(invalid("checkout", "checkout must be strictly after checkin"));
        }
        let nights = nights(checkin, checkout);
        if i64::from(nights) > MAX_NIGHTS {
            return Err(invalid("checkout", format!("maximum stay is {MAX_NIGHTS} nights")));
        }
        check_checkin(checkin, now)?;
        if self.occupancy <= 0 {
            return Err(invalid("occupancy", "occupancy must be greater than 0"));
        }

        let currency = match normalize_currency(self.currency).into_owned() {
            none if none.is_empty() => DEFAULT_CURRENCY.to_owned(),
            named => named,
        };
        if !is_shown_in(&currency) {
            return Err(invalid("currency", format!("unsupported currency: {}", self.currency)));
        }
        Ok(Stay {
            checkin,
            checkout,
            nights,
            currency,
        })
    }
}

/// Whether prices can be shown in a currency, given as its code in capitals.
#[must_use]
pub fn is_shown_in(currency: &str) -> bool {
    CURRENCIES.contains(&currency)
}

/// The nights between two dates; 0 when the second is not later.
pub(crate) fn nights(checkin: Date, checkout: Date) -> u32 {
    let days = checkout.duration_since(checkin).as_hours() / 24;
    u32::try_from(days).unwrap_or_default()
}

pub(crate) fn invalid(field: &str, message: impl Into<String>) -> ApiError {
    ApiError::invalid(message).with_field(field)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: Named = Named {
        property_id: "H1",
        room_id: "r",
        rate_id: "rate",
        checkin: "2027-06-01",
        checkout: "2027-07-01",
        occupancy: 2,
        currency: " sar ",
    };

    fn check(stay: Named) -> Result<Stay, (String, String)> {
        let now = "2027-06-01T23:59:59Z".parse().unwrap();
        stay.check(now).map_err(|error| (error.field, error.message))
    }

    #[test]
    fn a_good_stay_has_its_nights_and_its_currency() {
        let stay = check(GOOD).unwrap();
        assert_eq!((stay.nights, stay.currency.as_str()), (30, "SAR"));
        assert_eq!(check(Named { currency: "", ..GOOD }).unwrap().currency, "USD");
    }

    #[test]
    fn the_first_mistake_is_named() {
        let missing = Named {
            property_id: " ",
            room_id: "",
            ..GOOD
        };
        let wrong = [
            (missing, "property_id", "property_id is required"),
            (
                Named { checkin: "", ..GOOD },
                "checkin",
                "checkin is required (YYYY-MM-DD)",
            ),
            (
                Named {
                    checkout: "2027-7-1",
                    ..GOOD
                },
                "checkout",
                "checkout must be YYYY-MM-DD",
            ),
            (
                Named {
                    checkout: "2027-06-01",
                    ..GOOD
                },
                "checkout",
                "checkout must be strictly after checkin",
            ),
            (
                Named {
                    checkout: "2027-07-02",
                    ..GOOD
                },
                "checkout",
                "maximum stay is 30 nights",
            ),
            (
                Named { occupancy: 0, ..GOOD },
                "occupancy",
                "occupancy must be greater than 0",
            ),
            (
                Named {
                    currency: "xyz ",
                    ..GOOD
                },
                "currency",
                "unsupported currency: xyz ",
            ),
        ];
        for (stay, field, message) in wrong {
            assert_eq!(check(stay).unwrap_err(), (field.to_owned(), message.to_owned()));
        }
    }
}
