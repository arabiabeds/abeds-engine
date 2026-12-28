//! The requests of a client that lead to a booking at the supplier that waits: see `made_up::patient`.

use std::sync::Arc;

use abeds_search::Connections;
use axum::http::HeaderMap;
use jiff::Timestamp;
use laravel::Result;
use serde_json::{Value, json};

use crate::counter::Server;
pub use crate::made_up::patient::Patient;

pub const KEY: &str = "key-free";

impl Patient {
    /// The only supplier of the key, through the account of its own.
    pub async fn sells(self, server: &Server) -> Result<Arc<Self>> {
        let supplier = Arc::new(self);
        let rate_id = server.rate(KEY, "expedia").await;
        let live = server.shop.service.offer(KEY, &rate_id, Timestamp::MIN).unwrap();
        let account = live.seller.account_id.expect("the key has an account of its own");
        let mut connections = Connections::default();
        connections.insert_account(account, 1, true, supplier.clone());
        let connections = Arc::new(connections);
        server
            .shop
            .service
            .change(|setup| setup.connections = connections.clone());
        Ok(supplier)
    }
}

pub async fn token(server: &Server) -> String {
    let rate_id = server.rate(KEY, "expedia").await;
    let request = json!({"rate_id": rate_id}).to_string();
    let (status, _, answer) = server.send("/client/v1/bookings/quote", KEY, request).await;
    assert_eq!(status, 200, "{answer}");
    let answer: Value = serde_json::from_str(&answer).unwrap();
    answer["prebook_token"].as_str().unwrap().to_owned()
}

pub fn order(token: &str, reference: &str) -> Value {
    let guest = json!({"first_name": "Jane", "last_name": "Doe", "email": "jane@guest.example"});
    json!({"prebook_token": token, "client_reference": reference, "guest": guest})
}

pub async fn create(server: &Server, order: &Value) -> (u16, HeaderMap, Value) {
    let (status, headers, body) = server.post("/client/v1/bookings", KEY, order.to_string()).await;
    (status, headers, serde_json::from_str(&body).unwrap())
}
