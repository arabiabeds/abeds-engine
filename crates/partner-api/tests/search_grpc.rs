//! `abeds.v1.SearchService` on real hotel content, compared with what the Go service sends: see
//! `parity/goldens/search`. Needs the clone `abeds_catalogue`: see `parity/goldens/catalogue`.

#[path = "../../search/tests/golden/mod.rs"]
mod golden;
#[path = "../../search/tests/made_up/mod.rs"]
mod made_up;
mod shop;

use std::collections::HashMap;
use std::time::Duration;

use abeds_partner_api::grpc::search::service;
use abeds_partner_api::pb;
use abeds_partner_api::pb::search_service_client::SearchServiceClient;
use abeds_partner_api::session::Sessions;
use abeds_sessionlog::SessionId;
use laravel::{Application, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use shop::Shop;
use tonic::metadata::MetadataMap;
use tonic::service::Routes;
use tonic::{Code, Request, Status};

type Client = SearchServiceClient<Routes>;

#[derive(Deserialize)]
struct Case {
    stream: bool,
    key: String,
    /// The session the request names: a text, or `last` for the one of the request before.
    #[serde(default)]
    session: String,
    request: String,
    code: i32,
    message: String,
    named: bool,
    #[serde(default)]
    answer: String,
    #[serde(default)]
    last: String,
    log: Option<Value>,
}

/// What a client has at the end of a call.
#[derive(Default)]
struct Got {
    code: i32,
    message: String,
    session: String,
    answer: Option<pb::SearchResponse>,
    /// The last event, with all hotels in their order.
    last: Option<pb::SearchStreamEvent>,
}

#[laravel::test(app = made_up::app)]
async fn partners_get_the_answers_of_the_go_service(app: Application) -> Result<()> {
    let shop = Shop::open(&app).await?;
    let mut client = client(&shop, shop.sessions(), Duration::from_secs(20));
    let mut lines = golden::lines::<Value>("grpc.jsonl.gz").into_iter();
    let today = lines.next().unwrap()["today"].take();
    assert_eq!(today, shop::clock().strftime("%Y-%m-%d").to_string());

    let mut found = Vec::new();
    let mut last = Got::default();
    let mut last_key = String::new();
    for (at, line) in lines.enumerate() {
        let case: Case = serde_json::from_value(line).unwrap();
        let named = if case.session == "last" {
            &last.session
        } else {
            &case.session
        };
        let message = read::<pb::SearchRequest>(&case.request);
        let got = send(&mut client, case.stream, request(&case.key, named, message)).await;

        let head = json!([got.code, got.message, !got.session.is_empty()]);
        let mut differences = golden::differences(&json!([case.code, case.message, case.named]), &head);
        let answer = (!case.answer.is_empty()).then(|| read::<pb::SearchResponse>(&case.answer));
        let event = (!case.last.is_empty()).then(|| read::<pb::SearchStreamEvent>(&case.last));
        for (go, rust) in [(json!(answer), json!(got.answer)), (json!(event), json!(got.last))] {
            let rust = serde_json::from_str(&shop.comparable(&case.key, &rust.to_string())).unwrap();
            differences.extend(golden::differences(&go, &rust));
        }

        // Go starts a new session for every search over gRPC, also when the client names one.
        let continues = case.session == "last" && case.key == last_key;
        assert_eq!(continues, !named.is_empty() && got.session == *named);
        if !got.session.is_empty() {
            shop.ended(&got.session).await?;
        }
        if let Some(log) = case.log.filter(|_| !continues && case.session != "last") {
            let mut rust = shop.logged(&got.session).await?;
            let mut go: Value = serde_json::from_str(&shop::nameless(&log.to_string())).unwrap();
            for log in [&mut go, &mut rust] {
                for entry in log["entries"].as_array_mut().unwrap() {
                    let body = entry["body"].take();
                    entry["body"] = without_empty(&serde_json::from_str(body.as_str().unwrap()).unwrap_or_default());
                }
            }
            differences.extend(golden::differences(&without_empty(&go), &without_empty(&rust)));
        }
        found.extend(
            differences
                .iter()
                .map(|difference| format!("{at} of {}: {difference}", case.key)),
        );
        (last, last_key) = (got, case.key);
    }
    golden::assert_none(&found);
    Ok(())
}

/// Nobody gets in without a valid signature, and then no session is named either.
#[laravel::test(app = made_up::app)]
async fn a_call_needs_a_signature(app: Application) -> Result<()> {
    let shop = Shop::open(&app).await?;
    let mut client = client(&shop, shop.sessions(), Duration::from_secs(20));
    let unsigned = client.search(pb::SearchRequest::default()).await.unwrap_err();
    assert_eq!(unsigned.code(), Code::Unauthenticated);
    let expected = r#"missing authorization metadata: expected "ABEDS apikey=…,signature=…,timestamp=…""#;
    assert_eq!(unsigned.message(), expected);

    let mut forged = request("key-free", "", pb::SearchRequest::default());
    let signature = shop::signed("key-some").replace("key-some", "key-free");
    forged
        .metadata_mut()
        .insert("authorization", signature.parse().unwrap());
    let forged = client.search_stream(forged).await.unwrap_err();
    assert_eq!(forged.code(), Code::Unauthenticated);
    assert_eq!(forged.message(), "invalid api key or signature");
    assert!(session_of(forged.metadata()).is_empty());
    Ok(())
}

/// The first hotels are out when the time is over, so the failure ends the stream.
#[laravel::test(app = made_up::app)]
async fn a_search_has_a_ceiling(app: Application) -> Result<()> {
    let shop = Shop::open(&app).await?;
    shop.with_an_endless_supplier();
    let too_long = (i32::from(Code::Internal), "the search took too long to complete");

    let mut hurried = client(&shop, shop.sessions(), Duration::ZERO);
    for is_stream in [false, true] {
        let got = send(&mut hurried, is_stream, request("key-test", "", in_istanbul())).await;
        assert_eq!((got.code, &*got.message), too_long);
        assert!(got.last.is_none());
        let (logged, entries) = shop.ended(&got.session).await?;
        assert_eq!((&*logged.status, entries.last().unwrap().status), ("error", 500));
    }

    let mut patient = client(&shop, shop.sessions(), Duration::from_secs(3));
    let got = send(&mut patient, true, request("key-test", "", in_istanbul())).await;
    assert_eq!((got.code, &*got.message), too_long);
    assert!(
        got.last
            .is_some_and(|event| !event.complete && !event.properties.is_empty())
    );
    let (logged, entries) = shop.ended(&got.session).await?;
    let answer = entries.last().unwrap();
    assert_eq!((&*logged.status, answer.status), ("error", 500));
    assert_eq!(answer.meta["error_code"], "internal");
    Ok(())
}

/// A client that ends its call gets no answer, and the log says so.
#[laravel::test(app = made_up::app)]
async fn a_client_that_leaves_is_noted(app: Application) -> Result<()> {
    let shop = Shop::open(&app).await?;
    shop.with_an_endless_supplier();
    let mut client = client(&shop, shop.sessions(), Duration::from_secs(20));

    // It leaves while the search still waits for a supplier, and the search does not go on alone.
    let mut stream = client
        .search_stream(request("key-test", "", in_istanbul()))
        .await
        .unwrap();
    let session = session_of(stream.metadata());
    assert!(!stream.get_mut().message().await.unwrap().unwrap().complete);
    drop(stream);
    // The next step of the same session, because the answer that would name a new one never comes.
    for step in [1, 2] {
        if step == 2 {
            let search = client.search(request("key-test", &session, in_istanbul()));
            assert!(tokio::time::timeout(Duration::from_millis(500), search).await.is_err());
        }
        let (logged, entries) = shop.ended(&session).await?;
        assert_eq!((&*logged.status, logged.steps), ("error", step));
        assert_eq!(entries.last().unwrap().meta["client_gone"], true);
    }
    Ok(())
}

/// Without a log every answer still names a session, so a client can always send one.
#[laravel::test(app = made_up::app)]
async fn a_session_is_named_without_a_log(app: Application) -> Result<()> {
    let shop = Shop::open(&app).await?;
    let mut client = client(&shop, Sessions(None), Duration::from_secs(20));
    let answer = client.search(request("key-test", "", in_istanbul())).await.unwrap();
    assert!(SessionId::parse(&session_of(answer.metadata())).is_some());
    Ok(())
}

fn client(shop: &Shop, sessions: Sessions, ceiling: Duration) -> Client {
    let service = service(shop.searches(ceiling), &shop::clients(), &sessions);
    SearchServiceClient::new(Routes::new(service))
}

fn request(key: &str, session: &str, message: pb::SearchRequest) -> Request<pb::SearchRequest> {
    let mut request = Request::new(message);
    let metadata = request.metadata_mut();
    metadata.insert("authorization", shop::signed(key).parse().unwrap());
    if !session.is_empty() {
        metadata.insert("x-abeds-session", session.parse().unwrap());
    }
    request
}

fn in_istanbul() -> pb::SearchRequest {
    pb::SearchRequest {
        checkin: "2027-06-01".to_owned(),
        checkout: "2027-06-03".to_owned(),
        destination: "Istanbul".to_owned(),
        ..Default::default()
    }
}

async fn send(client: &mut Client, is_stream: bool, request: Request<pb::SearchRequest>) -> Got {
    let refused = |refusal: Status| Got {
        code: refusal.code().into(),
        message: refusal.message().to_owned(),
        session: session_of(refusal.metadata()),
        ..Default::default()
    };
    if !is_stream {
        return match client.search(request).await {
            Ok(answer) => Got {
                session: session_of(answer.metadata()),
                answer: Some(pb::SearchResponse {
                    execution_time_ms: 0,
                    ..answer.into_inner()
                }),
                ..Default::default()
            },
            Err(refusal) => refused(refusal),
        };
    }

    let answer = match client.search_stream(request).await {
        Ok(answer) => answer,
        Err(refusal) => return refused(refusal),
    };
    let session = session_of(answer.metadata());
    let mut events = answer.into_inner();
    let mut hotels: HashMap<String, pb::PropertyAvailability> = HashMap::new();
    let mut last: Option<pb::SearchStreamEvent> = None;
    let mut got = loop {
        match events.message().await {
            Ok(Some(event)) => {
                assert!(event.revision > last.as_ref().map_or(0, |last| last.revision));
                assert_eq!(event.complete, event.summary.is_some());
                let sent = event.properties.iter();
                hotels.extend(sent.map(|hotel| (hotel.property_id.clone(), hotel.clone())));
                for id in &event.removed_property_ids {
                    assert!(hotels.remove(id).is_some());
                }
                last = Some(event);
            }
            Ok(None) => break Got::default(),
            Err(failure) => break refused(failure),
        }
    };
    got.session = session;
    got.last = last.map(|mut event| {
        let order = std::mem::take(&mut event.ordered_property_ids);
        assert_eq!(order.len(), hotels.len());
        event.properties = order.iter().map(|id| hotels[id].clone()).collect();
        event.removed_property_ids.clear();
        event.revision = 0;
        if let Some(summary) = &mut event.summary {
            summary.execution_time_ms = 0;
        }
        event
    });
    got
}

fn session_of(metadata: &MetadataMap) -> String {
    let session = metadata.get("x-abeds-session");
    session.map_or_else(String::new, |session| session.to_str().unwrap().to_owned())
}

fn read<M: prost::Message + Default>(hexadecimal: &str) -> M {
    M::decode(&*hex::decode(hexadecimal).unwrap()).unwrap()
}

/// The two logs name an empty field or leave it out, each in its own way.
fn without_empty(value: &Value) -> Value {
    match value {
        Value::Array(values) => values.iter().map(without_empty).collect(),
        Value::Object(fields) => {
            let fields = fields.iter().map(|(name, value)| (name.clone(), without_empty(value)));
            Value::Object(fields.filter(|(_, value)| !is_empty(value)).collect())
        }
        other => other.clone(),
    }
}

fn is_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Bool(value) => !value,
        Value::Number(number) => number.as_f64() == Some(0.0),
        Value::String(text) => text.is_empty(),
        Value::Array(values) => values.is_empty(),
        Value::Object(fields) => fields.is_empty(),
    }
}
