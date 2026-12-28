//! A provider that answers what a test tells it to. Nothing leaves the machine: a request that no answer was given for
//! gets a 404.

use hmac::{Hmac, KeyInit as _, Mac as _};
use laravel::Application;
use laravel::http::client::{self, HttpFake, Request};
use laravel::http::{HeaderMap, HeaderValue};
use sha2::Sha256;

pub fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .create()
}

/// Answers by method and path, `POST /payments` for example. Of two answers to the same request the first counts.
pub fn provider(answers: &[(&'static str, u16, &'static str)]) -> HttpFake {
    let answers = answers.to_vec();
    client::fake().with("*", move |request: &Request| {
        let called = called(request);
        let answer = answers.iter().find(|(request, _, _)| *request == called);
        let (_, status, body) = answer.copied().unwrap_or(("", 404, ""));
        client::response()
            .status(status)
            .header("content-type", "application/json")
            .body(body)
    })
}

/// The method and the path of a request, without the query.
pub fn called(request: &Request) -> String {
    let url = request.url();
    let path = url.split_once("://").map_or(url, |(_, rest)| rest);
    let path = path.split_once('/').map_or("", |(_, path)| path);
    format!("{} /{}", request.method(), path.split('?').next().unwrap_or_default())
}

pub fn calls(provider: &HttpFake) -> Vec<String> {
    provider.sent().iter().map(called).collect()
}

pub fn signed(name: &'static str, signature: &str) -> HeaderMap {
    HeaderMap::from_iter([(name.parse().unwrap(), HeaderValue::from_str(signature).unwrap())])
}

pub fn hmac(secret: &str, text: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(text.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}
