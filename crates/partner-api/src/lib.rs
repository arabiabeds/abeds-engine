//! The frozen Client API v1: REST, Server-Sent Events and gRPC (`abeds.v1`).
//!
//! Partners have built against v1, so it only grows: a field may be added, but none is renamed,
//! removed or given another meaning. A breaking change is a v2 next to it.
//!
//! - `v1`: the JSON answers, one module per part of the API
//! - `pb`: the gRPC messages and services, generated from `proto/abeds/v1`
//! - `rest`: the HTTP side: gateway, sign-in, session log, input and output, and the endpoints
//! - `grpc`: the gRPC side: sign-in, session log and the services
//! - `search`, `booking`, `change`, `messaging`, `webhooks`, `content`, `geography`, `session`: what REST
//!   and gRPC share
//! - `agencies`: what the retail site has to learn from the portal
//! - `api`: which of all this one deployment serves
//! - `server`: the listener of gRPC

pub mod agencies;
pub mod api;
pub mod booking;
mod change;
pub mod content;
mod geography;
pub mod grpc;
mod messaging;
pub mod rest;
pub mod search;
pub mod server;
pub mod session;
pub mod v1;
pub mod webhooks;

macro_rules! contract {
    ($($name:literal),*) => {
        [$((concat!("abeds/v1/", $name), include_str!(concat!("../../../proto/abeds/v1/", $name)))),*]
    };
}

/// The gRPC contract as partners get it: the texts that [`pb`] is made of, under the paths by which they name each other.
pub const PROTOS: [(&str, &str); 7] = contract![
    "booking.proto",
    "common.proto",
    "content.proto",
    "geography.proto",
    "messaging.proto",
    "search.proto",
    "webhook.proto"
];

/// The generated `abeds.v1` messages and services.
pub mod pb {
    tonic::include_proto!("abeds.v1");

    /// The compiled `.proto` files, by which a gRPC client can discover the API (reflection).
    pub const DESCRIPTOR: &[u8] = tonic::include_file_descriptor_set!("abeds_v1");
}

#[cfg(test)]
mod tests {
    use super::PROTOS;

    #[test]
    fn partners_get_the_whole_contract() {
        let folder = std::fs::read_dir("../../proto/abeds/v1").unwrap();
        let mut files: Vec<_> = folder
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .collect();
        files.sort_unstable();
        assert_eq!(
            PROTOS.map(|(path, _)| path.trim_start_matches("abeds/v1/")).to_vec(),
            files
        );
    }
}
