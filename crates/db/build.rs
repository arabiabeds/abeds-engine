//! Rebuilds the crate when a migration or schema file is added or deleted.
//!
//! `migrations!` and `schema!` read both directories at compile time, and Cargo by itself only
//! notices an edit to a file it already knows. Without these lines a new migration would be missing
//! from the binary until something else changed.

fn main() {
    println!("cargo::rerun-if-changed=database/migrations");
    println!("cargo::rerun-if-changed=database/schema");
}
