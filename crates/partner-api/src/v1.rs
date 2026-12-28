//! The v1 answer types, in the contract's field order.
//!
//! An answer is compared with the Go service's byte for byte, which fixes three things here:
//!
//! - the order of the fields is the order on the wire, so a new field has one right place
//! - a field that Go leaves out when it is empty is skipped here in the same way
//! - a list is never `null`: every list of a v1 answer is built empty at least
//!
//! `#[serde(default)]` is for reading an answer back, where a skipped field is missing.
//!
//! Values such as a status or a type are plain text, not enums: the contract lets a partner meet a
//! value it does not know.

pub mod booking;
pub mod change;
pub mod content;
pub mod geography;
pub mod messaging;
pub mod meta;
pub mod rate;
pub mod search;
pub mod webhook;

/// For `skip_serializing_if`: the zero value of a number or a boolean, which Go's `omitempty`
/// leaves out too.
fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}
