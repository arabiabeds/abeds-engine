//! Types and rules every other crate shares. No I/O.
//!
//! - [`decode`]: a supplier's JSON read as leniently as Go reads it.
//! - [`error`]: the refusal a partner reads.
//! - [`image_links`]: our own address for a supplier's image.
//! - [`json`]: JSON text equal to the Go service's, byte for byte.
//! - [`metrics`]: what this process has done since it started, counted.
//! - [`seal`]: encryption of stored secrets and supplier state.
//! - [`shelf`]: things kept in memory for their owner.
//! - [`url`]: query strings and path segments as Go writes them.

pub mod decode;
pub mod error;
pub mod image_links;
pub mod json;
pub mod metrics;
pub mod seal;
pub mod shelf;
pub mod url;
