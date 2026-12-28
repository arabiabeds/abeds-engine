//! How an amount of money is bound to a statement.

use laravel::db::{Nullable, Value};

/// An amount bound to a `numeric` column the way the Go driver binds it: as its shortest decimal
/// text. Bound as a double, PostgreSQL keeps 15 digits first and can round to another cent.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Money(pub f64);

impl From<Money> for Value<'_> {
    fn from(amount: Money) -> Self {
        Self::Text(Some(amount.0.to_string().into()))
    }
}

impl From<&Money> for Value<'_> {
    fn from(amount: &Money) -> Self {
        (*amount).into()
    }
}

impl Nullable for Money {
    fn null() -> Value<'static> {
        Value::Text(None)
    }
}
