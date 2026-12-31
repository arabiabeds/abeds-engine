//! What an operator finds as a client or an agency, and books for the agency, compared with the Go service. See
//! `parity/goldens/act_as`. Needs the clone `abeds_catalogue`: see `parity/goldens/catalogue`.

mod desk;
#[path = "../crates/search/tests/golden/mod.rs"]
#[allow(dead_code)]
mod golden;
#[path = "../crates/search/tests/made_up/mod.rs"]
mod made_up;
#[path = "desk/portal.rs"]
#[allow(dead_code)]
mod portal;
#[path = "desk/post.rs"]
mod post;

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use abeds_partner_api::search::Searches;
use abeds_search::SearchService;
use abeds_sessionlog::SessionId;
use app::services::session_log::SessionLog;
use laravel::db;
use laravel::http::Method;
use laravel::testing::prelude::*;
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::desk::offers::Offers;
use crate::desk::recorded::{Masks, Sessions, forget_boards, session};
use crate::desk::{regex, run, script};
use crate::portal::{SITE, UNREADABLE, clean, cookie, json_or_text, set_up};
use crate::post::{Journal, Letter};

/// The tests use the same rows, so they take turns.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const ROWS: &str = include_str!("../parity/goldens/retail_bookings/rows.sql");
const ACTIONS: &str = include_str!("../parity/goldens/act_as/actions.sql");

/// Everybody who finds offers here.
const TENANTS: [&str; 15] = [
    "portal:parity-operator",
    "portal:parity-owner",
    "portal:parity-viewer",
    "internal-token:9000003",
    "retail:agency:9000001",
    "retail:agency:9000002",
    "retail:agency:9000003",
    "retail:agency:9000010",
    "retail:agency:9000030",
    "retail:agency:9000031",
    "retail:agency:9000034",
    "parity-one-limit",
    "parity-own-limit",
    "parity-free-1",
    "parity-free-3",
];

/// What is new each time and comes back in a later request, by the name it has in the recording.
static NEW: LazyLock<[(&str, Regex); 3]> = LazyLock::new(|| {
    [
        ("search", regex(r#""retail_search_id":"([^"]+)""#)),
        ("quote", regex(r#""quote_id":"([^"]+)""#)),
        ("run", regex(r#""search_run":\{"id":"([^"]+)""#)),
    ]
});

/// What one operator does after the other with the same search.
#[derive(Deserialize)]
struct Case {
    steps: Vec<Step>,
    #[serde(default)]
    sessions: Vec<Value>,
}

/// A request, or only SQL.
#[derive(Deserialize)]
struct Step {
    #[serde(default)]
    before: Vec<String>,
    headers: Option<BTreeMap<String, String>>,
    request: String,
    #[serde(default)]
    body: String,
    status: u16,
    answer: String,
    /// The place of its session in those of the case, or -1.
    session: i64,
    #[serde(default)]
    asked: Value,
    /// The booking whose rows are recorded.
    #[serde(default)]
    booking: i64,
    #[serde(default)]
    rows: Value,
    #[serde(default)]
    actions: Value,
    #[serde(default)]
    letters: Vec<Letter>,
}

/// The ids that this case has seen.
#[derive(Default)]
struct Seen(Vec<(String, String)>);

impl Seen {
    fn learn(&mut self, answer: &str) {
        for (kind, pattern) in &*NEW {
            let Some(id) = pattern.captures(answer).map(|found| found[1].to_owned()) else {
                continue;
            };
            let known = self.0.iter().filter(|(name, _)| name.starts_with(&format!("<{kind} ")));
            if !self.0.iter().any(|(_, other)| *other == id) {
                self.0.push((format!("<{kind} {}>", known.count()), id));
            }
        }
    }

    fn named(&self, text: &str) -> String {
        let ids = self.0.iter();
        ids.fold(text.to_owned(), |text, (name, id)| text.replace(id, name))
    }

    fn resolve(&self, text: &str) -> String {
        let ids = self.0.iter();
        ids.fold(text.to_owned(), |text, (name, id)| text.replace(name, id))
    }
}

fn on_the_clone() -> Application {
    portal::app_at(include_str!("../parity/goldens/act_as/recorded_at"))
}

async fn open(app: &Application) -> laravel::Result<Arc<SearchService>> {
    set_up(app).await?;
    script(include_str!("../parity/goldens/act_as/setup.sql")).await?;
    // Which suppliers somebody has is read at the start.
    let search = desk::open(app).await?;
    app.swap(portal::retail(app, &search).await?);
    app.swap(Searches {
        clock: made_up::clock,
        ..Searches::new(search.clone())
    });
    Ok(search)
}

#[laravel::test(app = on_the_clone)]
async fn operators_act_for_others_as_in_the_go_service(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let search = open(&app).await?;
    let log = app.resolve::<SessionLog>().await;

    let (mut found, mut count, mut journal) = (Vec::new(), 0, Journal::default());
    for (at, case) in desk::lines::<Case>("act_as/cases.jsonl.gz").enumerate() {
        *made_up::quote::NOW.lock().unwrap() = Some(made_up::clock());
        let mut offers = Offers::of(&search, TENANTS.map(str::to_owned).to_vec());
        let (mut go, mut rust, mut seen) = (Masks::default(), Masks::default(), Seen::default());
        let (mut sessions, mut any_part) = (Sessions::default(), Vec::new());
        for (n, step) in case.steps.iter().enumerate() {
            for sql in &step.before {
                run(sql).await?;
            }
            let Some((method, target)) = step.request.split_once(' ') else {
                continue;
            };
            count += 1;
            made_up::quote::ASKED.lock().unwrap().clear();
            let method = Method::from_bytes(method.as_bytes()).unwrap();
            let body = seen.resolve(&offers.resolve(&step.body));
            let mut request = app.request(method, format!("{SITE}{target}"));
            for (name, value) in step.headers.iter().flatten() {
                request = request.header(&name.to_ascii_lowercase(), seen.resolve(value));
            }
            let response = request.body(body).await;
            let id = response.header("x-abeds-session").unwrap_or_default().to_owned();
            let (status, answer) = (response.status().as_u16(), response.text());
            let asked = std::mem::take(&mut *made_up::quote::ASKED.lock().unwrap());
            seen.learn(&answer);
            let place = match &*id {
                "" => -1,
                id => sessions.ended(&log, id).await?,
            };

            let mut problems = golden::differences(&json!([step.status, step.session]), &json!([status, place]));
            let mut theirs = json_or_text(&go.hide(&step.answer));
            let mut ours = json_or_text(&rust.hide(&seen.named(&offers.named(&answer))));
            in_order(&mut theirs);
            in_order(&mut ours);
            // Go tells a program which supplier every rate is of, and ignores it when the program asks for one of them.
            let is_program = step.headers.iter().flatten().any(|(name, _)| name == "Authorization");
            if is_any_part(&theirs) && is_any_part(&ours) {
                any_part.push(place);
            } else if !is_program || !step.body.contains(r#""suppliers":"#) {
                problems.extend(golden::differences(&theirs, &ours));
            }
            // The framework reads a body before the handler does, and other mistakes come later.
            if (step.status, status) == (400, 400) && ours["error"]["message"] == UNREADABLE {
                problems.clear();
            }
            if target.contains("/act-as/") {
                problems.extend(golden::differences(&go.value(&step.asked), &rust.value(&json!(asked))));
            }
            if step.booking != 0 {
                let mut booked: Value =
                    serde_json::from_str(&rust.hide(&offers.named(&rows(ROWS, step.booking).await?)))?;
                let theirs = go.value(&step.rows);
                forget_boards(&theirs, &mut booked);
                problems.extend(golden::differences(&theirs, &booked));
                let actions: Value = serde_json::from_str(&rows(ACTIONS, step.booking).await?)?;
                problems.extend(golden::differences(&step.actions, &actions));
            }
            problems.extend(journal.differences(&step.letters, &mut go, &mut rust).await?);
            let who = step.headers.iter().flatten();
            let who = who.filter(|(name, _)| name.starts_with("X-Abeds") || *name == "Authorization");
            let who: Vec<_> = who.map(|(_, value)| value.as_str()).collect();
            let label = format!("case {at} step {n} {who:?}: {} {}", step.request, step.body);
            found.extend(problems.into_iter().map(|problem| format!("{label}\n    {problem}")));
        }
        let written = case.sessions.iter().zip(&sessions.0).zip(0..);
        for ((theirs, (id, _)), n) in written.filter(|(_, n)| !any_part.contains(n)) {
            let mut ours = session(&log, id).await?;
            let store = log.0.as_ref().unwrap();
            let header = store.find(&SessionId::parse(id).unwrap()).await?.unwrap();
            ours["organization"] = json!(header.organization_id);
            ours["principal"] = json!(header.principal);
            // A search that cannot be read says nothing about itself.
            if theirs["summary"].is_null() && ours["summary"] == json!({}) {
                ours["summary"] = Value::Null;
            }
            let ours = rust.value(&serde_json::from_str(&seen.named(&offers.named(&ours.to_string())))?);
            let problems = golden::differences(&go.value(theirs), &ours).into_iter();
            found.extend(problems.map(|problem| format!("case {at} session {n}: {problem}")));
        }
        if golden::is_enough(&found) {
            break;
        }
    }
    clean().await?;
    golden::assert_none(&found);
    assert!(count >= 2000, "{count} requests");
    Ok(())
}

/// A name that more hotels have than a search looks at. Which of them it takes is up to the database, and differs from one
/// day to another.
fn is_any_part(answer: &Value) -> bool {
    answer["resolved_destination"]["kind"] == "text" && answer["candidate_set"]["truncated"] == true
}

/// The suppliers answer in any order.
fn in_order(answer: &mut Value) {
    if let Some(timings) = answer["supplier_timings"].as_array_mut() {
        timings.sort_by_key(Value::to_string);
    }
}

/// The JSON that this query makes of a booking.
async fn rows(query: &'static str, booking: i64) -> laravel::Result<String> {
    let rows = db::default_connection()?.query(query).bind(booking);
    Ok(rows.select_one_as::<(String,)>().await?.unwrap().0)
}

/// An operator who books for agencies.
struct Desk<'a> {
    app: &'a Application,
}

impl Desk<'_> {
    async fn search(&self, who: &str, subject: &str, body: &Value) -> Value {
        let request = self.app.post(format!("{SITE}/api/v1/search")).header("cookie", who);
        request.header("x-abeds-act-as", subject).json(body).await.json()
    }

    /// A search for one hotel that has rates for this agency, and those rates.
    async fn offers(&self, who: &str, agency: i64) -> laravel::Result<(String, Vec<String>)> {
        let mut stay = json!({"region_id": "178043", "checkin": "2027-06-01", "checkout": "2027-06-03", "limit": 20});
        let subject = format!("agency:{agency}");
        let city = self.search(who, &subject, &stay).await;
        stay.as_object_mut().unwrap().remove("region_id");
        for hotel in city["properties"].as_array().unwrap() {
            stay["property_ids"] = json!([hotel["property_id"]]);
            let found = self.search(who, &subject, &stay).await;
            let rates = found["act_as"]["rates"].as_object();
            let rates: Vec<String> = rates.into_iter().flat_map(|rates| rates.keys().cloned()).collect();
            if let Some(id) = found["act_as"]["retail_search_id"]
                .as_str()
                .filter(|_| !rates.is_empty())
            {
                return Ok((id.to_owned(), rates));
            }
        }
        panic!("no hotel has a rate for this agency");
    }

    /// The first of these rates that its supplier still has.
    async fn quote(&self, who: &str, agency: i64) -> laravel::Result<(String, String)> {
        let (search_id, offers) = self.offers(who, agency).await?;
        for offer in offers {
            let form = json!({"agency_id": agency, "search_id": search_id, "offer_ids": [offer]});
            let (status, quoted) = portal::ask(self.app, who, "POST /internal/v1/act-as/bookings/quote", &form).await;
            if status == 200 {
                return Ok((search_id, quoted["quote"]["quote_id"].as_str().unwrap().to_owned()));
            }
        }
        panic!("no supplier has any of its rates");
    }
}

/// The agency's user whose booking it becomes could otherwise read what our staff pays for it, or book their quote.
#[laravel::test(app = on_the_clone)]
async fn nobody_else_finds_what_an_operator_searched(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    script(include_str!("../parity/goldens/act_as/move.sql")).await?;
    let desk = Desk { app: &app };
    let operator = cookie("parity-operator", None);
    let (search_id, quote_id) = desk.quote(&operator, 9_000_001).await?;

    let guest =
        json!({"first_name": "Jane", "last_name": "Doe", "email": "jane@guest.example", "phone": "+971501234567"});
    let form = json!({"agency_id": 9_000_001, "quote_id": quote_id, "guest": guest});
    // The user whose booking it would be, and an operator who did not quote it.
    let agent = desk::request(&app, 9_000_001, "GET", &format!("/retail/v1/searches/{search_id}")).await;
    let read = agent.await.status().as_u16();
    let agent = desk::request(&app, 9_000_001, "POST", "/retail/v1/bookings").await;
    let booked = agent.json(json!({"quote_id": quote_id, "guest": guest})).await;
    let other = cookie("parity-owner", Some(1));
    let (others, _) = portal::ask(&app, &other, "POST /internal/v1/act-as/bookings", &form).await;
    let is_untouched = db::query!("SELECT count(*) FROM own_portal.retail_bookings WHERE id > 9100000")
        .scalar::<i64>()
        .await?;
    // It is still there for the operator who asked, whatever the supplier says to it.
    let (own, answer) = portal::ask(&app, &operator, "POST /internal/v1/act-as/bookings", &form).await;
    clean().await?;

    assert_eq!((read, booked.status().as_u16(), others), (404, 404, 404));
    assert_eq!(is_untouched, Some(0));
    let message = answer["error"]["message"].as_str().unwrap_or_default();
    assert!(!message.contains("already used"), "{own} {answer}");
    Ok(())
}

/// The Go service ignores what a program asks here, although it names the supplier of every rate.
#[laravel::test(app = on_the_clone)]
async fn a_program_can_ask_for_the_rates_of_one_supplier(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    script(include_str!("../parity/goldens/act_as/move.sql")).await?;
    let stay = json!({"region_id": "178043", "checkin": "2027-06-01", "checkout": "2027-06-03", "limit": 20,
        "filters": {"suppliers": ["juniper"]}});
    let request = app.request(Method::POST, format!("{SITE}/internal/v1/search/by-location"));
    let request = request.header("authorization", "Bearer abeds_int_made-up-searches");
    let found: Value = request.json(&stay).await.json();
    clean().await?;

    let hotels = found["properties"].as_array().unwrap().iter();
    let rooms = hotels.flat_map(|hotel| hotel["rooms"].as_array().unwrap());
    let rates = rooms.flat_map(|room| room["rates"].as_array().unwrap());
    let suppliers: std::collections::BTreeSet<_> = rates.map(|rate| rate["supplier_code"].as_str().unwrap()).collect();
    assert_eq!(suppliers.into_iter().collect::<Vec<_>>(), ["juniper"]);
    Ok(())
}

/// A supplier has a limit of its own. This one is for everything else that does not end.
#[laravel::test(app = on_the_clone)]
async fn a_search_of_our_staff_ends(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let search = open(&app).await?;
    app.swap(Searches {
        clock: made_up::clock,
        ceiling: Duration::ZERO,
        ..Searches::new(search)
    });
    let stay = json!({"region_id": "178043", "checkin": "2027-06-01", "checkout": "2027-06-03"});
    let request = app.request(Method::POST, format!("{SITE}/internal/v1/search/by-location"));
    let request = request.header("authorization", "Bearer abeds_int_made-up-searches");
    let answer = request.json(&stay).await;
    clean().await?;

    assert_eq!(answer.status().as_u16(), 503);
    let error = &answer.json()["error"];
    assert_eq!(error["message"], "the search took too long to complete", "{error}");
    Ok(())
}

/// The searches of operators lie apart from those of the agents, also of the agency they act for.
#[laravel::test(app = on_the_clone)]
async fn an_operator_cannot_quote_what_an_agent_searched(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    script(include_str!("../parity/goldens/act_as/move.sql")).await?;
    let form = json!({"region_id": "178043", "checkin": "2027-06-01", "checkout": "2027-06-03"});
    let agent = desk::request(&app, 9_000_001, "POST", "/retail/v1/searches").await;
    let mut found: Value = agent.json(&form).await.json();
    while found["complete"] == false {
        let target = format!(
            "/retail/v1/searches/{}?after={}",
            found["search_id"].as_str().unwrap(),
            found["revision"]
        );
        found = desk::request(&app, 9_000_001, "GET", &target).await.await.json();
    }
    let offer = &found["hotels"][0]["rooms"][0]["rates"][0]["offer_id"];
    assert!(offer.is_string(), "{found}");

    let form = json!({"agency_id": 9_000_001, "search_id": found["search_id"], "offer_ids": [offer]});
    let operator = cookie("parity-operator", None);
    let (status, answer) = portal::ask(&app, &operator, "POST /internal/v1/act-as/bookings/quote", &form).await;
    clean().await?;

    assert_eq!(
        (status, &answer["error"]["code"]),
        (404, &json!("not_found")),
        "{answer}"
    );
    Ok(())
}
