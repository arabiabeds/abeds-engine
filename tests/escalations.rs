//! What our operations have to settle with suppliers, brought to Salesforce as the Go service does it. See
//! `parity/goldens/escalations`. Needs the test database: see `parity/test-db`.

#[path = "../crates/search/tests/golden/mod.rs"]
#[allow(dead_code)]
mod golden;
#[path = "../crates/search/tests/made_up/mod.rs"]
mod made_up;

use std::fs::File;
use std::io::{BufRead as _, BufReader};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use abeds_booking::BookingService;
use abeds_search::{Connections, SearchService};
use flate2::read::GzDecoder;
use laravel::db::{self, AssertSqlSafe};
use laravel::http::client::{self, HttpFake, Request};
use laravel::testing::prelude::*;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Round {
    before: Vec<String>,
    exchanges: Vec<Exchange>,
    rows: Value,
}

#[derive(Clone, Deserialize)]
struct Exchange {
    request: String,
    #[serde(default)]
    body: Value,
    status: u16,
    answer: Value,
}

fn with_salesforce() -> Application {
    looking_after_bookings("on")
}

/// The Go service does it.
fn next_to_go() -> Application {
    looking_after_bookings("off")
}

fn without_salesforce() -> Application {
    app::testing::configure()
        .with_envs([("BOOKING_RECONCILE", "on"), ("SF_INSTANCE_URL", "")])
        .create()
}

fn looking_after_bookings(switch: &str) -> Application {
    app::testing::configure()
        .with_envs([
            ("BOOKING_RECONCILE", switch),
            ("SF_CLIENT_ID", "client"),
            ("SF_CLIENT_SECRET", "secret"),
            ("SF_INSTANCE_URL", "https://salesforce.parity.example"),
            ("SF_PASSWORD", "password"),
            ("SF_PRICE_DISPUTE_QUEUE", "Parity_Prices"),
            ("SF_SUPPLIER_INCIDENT_QUEUE", "Parity_Incidents"),
            ("SF_USERNAME", "abeds@parity.example"),
        ])
        .create()
}

/// Signs us in, knows our kind of work and our queues, and answers the rest with `answer`.
fn salesforce(answer: impl Fn(String, Value) -> (u16, Value) + Send + Sync + 'static) -> HttpFake {
    client::fake()
        .with("*", move |request: &Request| {
            let url = url::Url::parse(request.url()).unwrap();
            let query = url.query_pairs().find(|(name, _)| name == "q");
            let (asked, body) = match query {
                Some((_, query)) => (format!("QUERY {}", in_one_line(&query)), Value::Null),
                None if url.path() == "/services/oauth2/token" => {
                    return client::response().json(json!({"access_token": "made up"}));
                }
                None => (
                    format!("{} {}", request.method(), url.path()),
                    serde_json::from_slice(request.body()).unwrap(),
                ),
            };
            let known = [
                ("FROM RecordType", "012MADEUP000001"),
                ("FROM Group", "00GMADEUP000001"),
            ];
            if let Some((_, id)) = known.iter().find(|(what, _)| asked.contains(what)) {
                return client::response().json(json!({"done": true, "records": [{"Id": id}]}));
            }
            let (status, answer) = answer(asked, body);
            client::response().status(status).json(answer)
        })
        .prevent_stray_requests()
}

fn in_one_line(query: &str) -> String {
    query.split_whitespace().collect::<Vec<_>>().join(" ")
}

async fn run(sql: &str) -> laravel::Result<()> {
    db::default_connection()?
        .query(AssertSqlSafe(sql.to_owned()))
        .update()
        .await?;
    Ok(())
}

async fn set_up() -> laravel::Result<()> {
    run(include_str!("../parity/goldens/escalations/setup.sql")).await
}

#[laravel::test(app = with_salesforce)]
async fn salesforce_hears_the_same_as_from_the_go_service(app: Application) -> laravel::Result<()> {
    let exchanges: Arc<Mutex<Vec<Exchange>>> = Arc::default();
    let unknown: Arc<Mutex<Vec<String>>> = Arc::default();
    let _salesforce = salesforce({
        let (exchanges, unknown) = (exchanges.clone(), unknown.clone());
        move |asked, body| {
            let mut exchanges = exchanges.lock().unwrap();
            let is_same = |exchange: &Exchange| {
                exchange.request == asked && golden::differences(&exchange.body, &body).is_empty()
            };
            let Some(at) = exchanges.iter().position(is_same) else {
                unknown.lock().unwrap().push(format!("{asked} {body}"));
                return (500, Value::Null);
            };
            let exchange = exchanges.remove(at);
            (exchange.status, exchange.answer)
        }
    });
    set_up().await?;
    let service = app.resolve::<BookingService>().await;

    let file = File::open("parity/goldens/escalations/rounds.jsonl.gz")?;
    let (mut told, mut found) = (0, Vec::new());
    for (at, line) in BufReader::new(GzDecoder::new(file)).lines().enumerate() {
        let round: Round = serde_json::from_str(&line?)?;
        for sql in &round.before {
            run(sql).await?;
        }
        told += round.exchanges.len();
        // What does not change is asked once, and by Go once for each of the two.
        let changing = |exchange: &Exchange| {
            !["FROM RecordType", "FROM Group"]
                .iter()
                .any(|what| exchange.request.contains(what))
        };
        let expected = round.exchanges.into_iter().filter(changing).map(|exchange| Exchange {
            request: in_one_line(&exchange.request),
            ..exchange
        });
        *exchanges.lock().unwrap() = expected.collect();
        service.escalate().await?;

        let unheard = std::mem::take(&mut *exchanges.lock().unwrap());
        let unheard = unheard
            .iter()
            .map(|exchange| format!("not told: {} {}", exchange.request, exchange.body));
        let unknown = std::mem::take(&mut *unknown.lock().unwrap());
        let unknown = unknown.iter().map(|request| format!("only told by us: {request}"));
        let mut problems: Vec<_> = unheard.chain(unknown).collect();
        let rows = db::default_connection()?.query(include_str!("../parity/goldens/escalations/rows.sql"));
        let rows: Value = serde_json::from_str(&rows.scalar::<String>().await?.unwrap())?;
        problems.extend(golden::differences(&round.rows, &rows));
        found.extend(problems.into_iter().map(|problem| format!("round {at}\n{problem}")));
        if golden::is_enough(&found) {
            break;
        }
    }
    golden::assert_none(&found);
    assert!(told > 500, "{told} exchanges");
    Ok(())
}

/// A create whose answer never came, so nothing is known but its key.
async fn an_incident() -> laravel::Result<()> {
    set_up().await?;
    run("UPDATE own_portal.suppliers SET name = 'Parity One GmbH' WHERE id = 9000001").await?;
    run(
        "INSERT INTO own_portal.bookings (booking_id, itinerary_id, property_id, checkin_date, checkout_date, status,
             total_amount, customer_first_name, customer_last_name, customer_email, supplier_id, supplier_code)
         VALUES ('made-up-1', '90000000001', 'exp:1', '2099-01-10', '2099-01-12', 'FAILED', 420, 'Jane', 'Doe',
             'jane@guest.example', 9000001, 'parity_one')",
    )
    .await?;
    run(
        "INSERT INTO own_portal.supplier_booking_incidents (booking_id, itinerary_id, kind, supplier_code, idempotency_key)
         VALUES ('made-up-1', '90000000001', 'outcome_unknown', 'parity_one', '6b1f0c2e-8d4a-4f1b-9c3e-2a7d5e6f8b90')",
    )
    .await
}

/// Our operators have named the supplier, and only its connection can say what became of our key there.
#[laravel::test(app = with_salesforce)]
async fn a_case_says_what_to_look_for(app: Application) -> laravel::Result<()> {
    let salesforce = salesforce(|asked, _| {
        if asked.starts_with("QUERY") {
            (200, json!({"done": true, "records": []}))
        } else {
            (201, json!({"id": "500000000000001", "success": true}))
        }
    });
    an_incident().await?;
    let supplier = made_up::MadeUp {
        code: "parity_one",
        account: 0,
        is_by_room: false,
        delay: Duration::ZERO,
        rooms: Arc::default(),
    };
    let mut connections = Connections::default();
    connections.insert_main(1, Arc::new(supplier));
    let search = app.resolve::<SearchService>().await;
    search.change(|setup| setup.connections = Arc::new(connections));

    app.tick("escalate-bookings").await?;
    app.tick("escalate-bookings").await?;

    let sent = salesforce.sent();
    let cases: Vec<Value> = sent
        .iter()
        .filter(|request| request.url().ends_with("/sobjects/Case"))
        .map(|request| serde_json::from_slice(request.body()).unwrap())
        .collect();
    let [case] = &cases[..] else {
        panic!("{} Cases for one incident", cases.len());
    };
    assert_eq!(
        case["Subject"],
        "[ABEDS failed booking made-up-1] Failed booking may exist at supplier - cancel or dispute at Parity One GmbH"
    );
    let description = case["Description"].as_str().unwrap();
    assert!(
        description.contains("\nOur reference at the supplier: 6b1f0c2e8d4a4f1b9c3e\n"),
        "{description}"
    );
    assert_eq!(case["OwnerId"], "00GMADEUP000001");
    Ok(())
}

#[laravel::test(app = without_salesforce)]
async fn without_salesforce_an_incident_waits(app: Application) -> laravel::Result<()> {
    it_waits(&app).await
}

#[laravel::test(app = next_to_go)]
async fn an_incident_is_left_to_the_go_service(app: Application) -> laravel::Result<()> {
    it_waits(&app).await
}

async fn it_waits(app: &Application) -> laravel::Result<()> {
    let _nobody = client::fake().prevent_stray_requests();
    an_incident().await?;
    app.tick("escalate-bookings").await?;
    let waiting = db::query!(
        "SELECT count(*) FROM own_portal.supplier_booking_incidents
         WHERE booking_id = 'made-up-1' AND sf_case_id IS NULL AND sf_attempts = 0 AND sf_claimed_until IS NULL"
    );
    assert_eq!(waiting.scalar::<i64>().await?, Some(1));
    Ok(())
}
