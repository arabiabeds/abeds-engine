//! What Salesforce is asked, and what is made of its answers. Nothing leaves the machine.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use abeds_salesforce::{Account, Credentials, Desk, Queue, Salesforce};
use laravel::Application;
use laravel::http::client::{self, FakeResponse, HttpFake, Request};
use serde::Deserialize;
use serde_json::{Value, json};

fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .create()
}

fn salesforce() -> Salesforce {
    let account = Account {
        address: "https://org.parity.example/".into(),
        login: "https://login.parity.example".into(),
        client_id: "client".into(),
        username: "abeds@parity.example".into(),
        credentials: Credentials::Password {
            client_secret: "client secret".into(),
            password: "password".into(),
        },
        version: String::new(),
    };
    Salesforce::new(account).unwrap()
}

/// Lets everybody in, with a new token each time, and answers the rest with `answer`.
fn provider(answer: impl Fn(&Request) -> FakeResponse + Send + Sync + 'static) -> HttpFake {
    let sessions = AtomicUsize::new(0);
    client::fake().with("*", move |request: &Request| {
        if request.url() == "https://login.parity.example/services/oauth2/token" {
            let session = sessions.fetch_add(1, Ordering::Relaxed) + 1;
            return client::response().json(json!({"access_token": format!("token {session}")}));
        }
        answer(request)
    })
}

fn token(request: &Request) -> &str {
    request.header("authorization").unwrap_or_default()
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "PascalCase")]
struct Case {
    id: String,
}

#[laravel::test(app = app)]
async fn a_query_reads_every_page(_app: Application) {
    let provider = provider(|request| {
        client::response().json(if request.url().contains("/query?") {
            json!({"done": false, "nextRecordsUrl": "/services/data/v64.0/query/01g-2", "records": [{"Id": "1"}]})
        } else {
            json!({"done": true, "records": [{"Id": "2", "Subject": "more than was asked"}]})
        })
    });
    let cases: Vec<Case> = salesforce()
        .query("SELECT Id FROM Case WHERE Subject LIKE '%a+b%'")
        .await
        .unwrap();
    assert_eq!(cases, [Case { id: "1".into() }, Case { id: "2".into() }]);
    let sent = provider.sent();
    assert_eq!(sent.len(), 3);
    assert!(
        sent[1]
            .url()
            .starts_with("https://org.parity.example/services/data/v64.0/query?q=SELECT")
    );
    assert!(sent[1].url().contains("%25a%2Bb%25"), "{}", sent[1].url());
    assert_eq!(
        sent[2].url(),
        "https://org.parity.example/services/data/v64.0/query/01g-2"
    );
}

#[laravel::test(app = app)]
async fn a_session_that_is_over_is_renewed_once(_app: Application) {
    let _provider = provider(|request| {
        if token(request) == "Bearer token 1" {
            return client::response().status(401);
        }
        client::response().json(json!({"done": true, "records": []}))
    });
    let salesforce = salesforce();
    // Both find out at the same moment, and only one signs in again.
    let (first, second) = tokio::join!(salesforce.query::<Case>("1"), salesforce.query::<Case>("2"));
    assert!(first.unwrap().is_empty() && second.unwrap().is_empty());
    salesforce.query::<Case>("3").await.unwrap();
    let sign_ins = |provider: &HttpFake| {
        let sent = provider.sent();
        sent.iter().filter(|request| request.url().contains("oauth2")).count()
    };
    assert_eq!(sign_ins(&_provider), 2);
}

#[laravel::test(app = app)]
async fn somebody_who_may_not_enter_does_not_try_for_ever(_app: Application) {
    let provider = provider(|_| {
        client::response()
            .status(401)
            .json(json!([{"errorCode": "INVALID_SESSION_ID", "message": "Session expired or invalid"}]))
    });
    let error = salesforce().query::<Case>("1").await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "salesforce: 401 INVALID_SESSION_ID Session expired or invalid"
    );
    assert_eq!(provider.sent().len(), 4);
}

#[laravel::test(app = app)]
async fn an_owner_that_is_given_stays(_app: Application) {
    let provider = provider(|_| {
        client::response()
            .status(201)
            .json(json!({"id": "500", "success": true}))
    });
    let salesforce = salesforce();
    let id = salesforce
        .create("Case", &json!({"Subject": "Hello", "OwnerId": "00G"}))
        .await;
    assert_eq!(id.unwrap(), "500");
    salesforce
        .create("CaseComment", &json!({"CommentBody": "Hello"}))
        .await
        .unwrap();
    let sent = provider.sent();
    assert_eq!(
        sent[1].url(),
        "https://org.parity.example/services/data/v64.0/sobjects/Case"
    );
    assert_eq!(sent[1].header("sforce-auto-assign"), Some("false"));
    assert_eq!(sent[2].header("sforce-auto-assign"), None);
}

#[laravel::test(app = app)]
async fn a_refusal_says_why(_app: Application) {
    let _provider = provider(|request| {
        if request.url().ends_with("/Case") {
            return client::response()
                .status(400)
                .json(json!([{"errorCode": "STRING_TOO_LONG", "message": "Subject: data value too large"}]));
        }
        let errors = json!([{"statusCode": "REQUIRED_FIELD_MISSING", "message": "ParentId"}]);
        client::response().json(json!({"id": null, "success": false, "errors": errors}))
    });
    let salesforce = salesforce();
    let error = salesforce.create("Case", &json!({})).await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "salesforce: 400 STRING_TOO_LONG Subject: data value too large"
    );
    let error = salesforce.create("CaseComment", &json!({})).await.unwrap_err();
    assert_eq!(error.to_string(), "salesforce: 200 REQUIRED_FIELD_MISSING ParentId");
}

/// Our staff finds a Case by its beginning, and one that is open is not lost because its number is unknown.
#[laravel::test(app = app)]
async fn a_case_is_open_without_its_number(_app: Application) {
    let provider = provider(|request| {
        if request.url().ends_with("/Case") {
            return client::response()
                .status(201)
                .json(json!({"id": "500", "success": true}));
        }
        if request.url().contains("CaseNumber") {
            return client::response().status(503);
        }
        client::response().json(json!({"done": true, "records": [{"Id": "found"}]}))
    });
    let desk = Desk::new(Arc::new(salesforce()));
    let queue = Queue::new(" Our_Queue ");
    for _ in 0..2 {
        assert_eq!(desk.id_of(&queue).await.unwrap(), Some("found"));
        let case = desk
            .open(&"ü".repeat(300), json!({"Origin": "Automation"}))
            .await
            .unwrap();
        assert_eq!((&*case.id, case.number), ("500", None));
    }
    let sent = provider.sent();
    let created = sent.iter().filter(|request| request.url().ends_with("/Case"));
    for request in created {
        let fields: Value = serde_json::from_slice(request.body()).unwrap();
        let expected = json!({"Origin": "Automation", "RecordTypeId": "found", "Subject": "ü".repeat(240)});
        assert_eq!(fields, expected);
    }
    // The queue and the kind of the Case do not change, so they are asked for once.
    let asked = |what: &str| sent.iter().filter(|request| request.url().contains(what)).count();
    assert_eq!([asked("FROM+Group"), asked("FROM+RecordType")], [1, 1]);
}

#[laravel::test(app = app)]
async fn a_queue_that_is_not_there_is_named(_app: Application) {
    let provider = provider(|_| client::response().json(json!({"done": true, "records": []})));
    let desk = Desk::new(Arc::new(salesforce()));
    assert_eq!(desk.id_of(&Queue::new(" ")).await.unwrap(), None);
    assert!(provider.sent().is_empty());
    let queue = Queue::new("Misspelt");
    let error = desk.id_of(&queue).await.unwrap_err();
    assert_eq!(error.to_string(), "salesforce: there is no queue Misspelt");
}
