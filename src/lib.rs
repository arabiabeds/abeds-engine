//! The application: the framework's wiring around the crates under `crates/`.
//!
//! The binary (`main.rs`) and the tests (`testing.rs`) both start from [`configure`]. Business
//! rules live in the crates; here are the configuration, the services built from it, the routes and
//! what runs by itself.

mod app;
pub mod config;
mod console;
pub mod events;
pub mod http;
pub mod listeners;
pub mod routes;
pub mod services;
pub mod testing;

pub use app::{configure, create, create_server, prepare};
