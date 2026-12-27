//! Searches of made-up agencies over the API of the retail site, compared with what the Go service answers and keeps
//! in its session log: see `parity/goldens/retail_search`. Needs the clone `abeds_catalogue`: see
//! `parity/goldens/catalogue`.

#[path = "../crates/search/tests/made_up/mod.rs"]
mod made_up;

mod desk;

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use abeds_search::{Connections, SearchService};
use abeds_sessionlog::SessionId;
use app::services::session_log::SessionLog;
use jiff::Timestamp;
use laravel::db;
use laravel::testing::prelude::*;
use regex::{Captures, Regex};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use desk::{comparable, difference, regex, run};

static OFFER: LazyLock<Regex> = LazyLock::new(|| regex(r#""([0-9a-f]{32})""#));
static KEY: LazyLock<Regex> = LazyLock::new(|| regex(r#""content_key":"([0-9a-f]{16})""#));
static MOVING: LazyLock<Regex> = LazyLock::new(|| regex(r#""(elapsed_ms|revision|revisions)":\d+"#));
static EVENT_ID: LazyLock<Regex> = LazyLock::new(|| regex("(?m)^id: [0-9]+$"));
static SEARCH: LazyLock<Regex> = LazyLock::new(|| regex("rs_[0-9a-f]{32}"));

#[derive(Deserialize)]
struct Step {
    /// Who asks. 0 stands for SQL that runs in between.
    user: i64,
    request: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    status: u16,
    answer: String,
    /// The first hotels of a search as they are and the others as `<id> <fingerprint>`.
    #[serde(default)]
    hotels: Vec<String>,
    log: Option<Log>,
}

/// What is kept of the request that started a search.
#[derive(Clone, Debug, PartialEq, Deserialize)]
struct Log {
    kind: String,
    owner: String,
    client: String,
    organization: i64,
    steps: i64,
    summary: String,
    entries: BTreeMap<String, String>,
}

fn on_the_clone() -> Application {
    desk::app_at(include_str!("../parity/goldens/retail_search/recorded_at"))
}

/// The numbers the recording has for ids that are new each time, given in the order they turn up.
#[derive(Default)]
struct Masks {
    searches: Vec<String>,
    keys: Vec<String>,
}

impl Masks {
    fn hide(&mut self, service: &SearchService, tenant: &str, text: &str) -> String {
        let text = OFFER.replace_all(text, |id: &Captures| {
            let Some(live) = service.offer(tenant, &id[1], Timestamp::MIN) else {
                return id[0].to_owned();
            };
            let found = live.found();
            match found.bed {
                0 => format!("\"<{}>\"", found.offer.rate_id),
                bed => format!("\"<{}+{bed}>\"", found.offer.rate_id),
            }
        });
        let text = MOVING.replace_all(&text, "\"$1\":0");
        let text = EVENT_ID.replace_all(&text, "id: 0");
        let text = KEY.replace_all(&text, |key: &Captures| {
            format!("\"content_key\":\"<key {}>\"", place(&mut self.keys, &key[1]))
        });
        let search = |id: &Captures| format!("<search {}>", place(&mut self.searches, &id[0]));
        SEARCH.replace_all(&text, search).into_owned()
    }
}

fn place(known: &mut Vec<String>, id: &str) -> usize {
    known.iter().position(|other| other == id).unwrap_or_else(|| {
        known.push(id.to_owned());
        known.len() - 1
    })
}

/// The tests of this file take turns, because they have the same agencies.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[laravel::test(app = on_the_clone)]
async fn agents_find_what_they_find_with_the_go_service(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let mut steps = steps().peekable();
    let kept: Vec<(String, String)> = db::query!("SELECT key, value FROM own_portal.retail_settings")
        .select_as()
        .await?;

    clean().await?;
    while let Some(step) = steps.next_if(|step| step.user == 0) {
        run(&step.request).await?;
    }
    let agencies: Vec<(i64, i64)> = db::query!("SELECT id, agency_id FROM own_portal.retail_users WHERE id >= 9000000")
        .select_as()
        .await?;
    let tenants: HashMap<i64, String> = agencies
        .into_iter()
        .map(|(user, agency)| (user, format!("retail:agency:{agency}")))
        .collect();
    // Only now: which suppliers an agency has is read here.
    let service = desk::open(&app).await?;
    let log = app.resolve::<SessionLog>().await;

    let mut masks = Masks::default();
    let (mut different, mut count) = (Vec::new(), 0);
    for (at, step) in steps.enumerate() {
        if step.user == 0 {
            run(&step.request).await?;
            continue;
        }
        count += 1;
        let tenant = &tenants[&step.user];
        let (method, target) = step.request.split_once(' ').unwrap();
        let named = regex("<search%20([0-9]+)>");
        let target = named.replace_all(target, |found: &Captures| {
            masks.searches[found[1].parse::<usize>().unwrap()].clone()
        });
        let request = desk::request(&app, step.user, method, &target).await;
        let mut request = request.body(step.body.clone());
        for (name, value) in &step.headers {
            request = request.header(name, value.clone());
        }
        let response = request.await;
        let status = response.status().as_u16();
        let logged = response.header("x-abeds-session").unwrap_or_default().to_owned();
        let mut answer = data_last(&response.text());
        let is_search = answer.starts_with("{\"search_id\":\"rs_");
        // The recording has only the last state of a search.
        while is_search && !answer.contains("\"complete\":true") {
            let state: Value = serde_json::from_str(&answer).unwrap();
            let (id, seen) = (state["search_id"].as_str().unwrap(), &state["revision"]);
            let target = format!("/retail/v1/searches/{id}?after={seen}");
            answer = desk::request(&app, step.user, "GET", &target).await.await.text();
        }
        let mut answer = masks.hide(&service, tenant, &answer);
        let mut problems = Vec::new();
        let mut compare = |what: &str, ours: &str, theirs: &str| {
            if ours != theirs {
                problems.push(difference(what, ours, theirs));
            }
        };
        if answer.contains("\"hotels\":[") {
            let (head, hotels) = split(&answer);
            let whole = step.hotels.iter().take_while(|hotel| hotel.starts_with('{')).count();
            for (place, hotel) in hotels.iter().enumerate() {
                let ours = if place < whole { hotel.clone() } else { print(hotel) };
                let theirs = step.hotels.get(place).map_or("", |theirs| theirs);
                compare(&format!("hotel {place}"), &ours, theirs);
            }
            compare("hotels", &hotels.len().to_string(), &step.hotels.len().to_string());
            answer = head;
        }
        compare("status", &status.to_string(), &step.status.to_string());
        compare("answer", &comparable(&answer), &comparable(&step.answer));
        if let Some(mut theirs) = step.log.clone() {
            theirs.summary = comparable(&theirs.summary);
            for meta in theirs.entries.values_mut() {
                *meta = comparable(meta);
            }
            let ours = kept_of(&log, &logged, |text| masks.hide(&service, tenant, text)).await?;
            compare("log", &format!("{ours:?}"), &format!("{theirs:?}"));
        }
        if !problems.is_empty() {
            let Step {
                user, request, body, ..
            } = &step;
            different.push(format!("{at} user {user}: {request} {body}\n{}", problems.join("\n")));
        }
    }

    for (key, value) in kept {
        db::query!("UPDATE own_portal.retail_settings SET value = {value} WHERE key = {key}")
            .update()
            .await?;
    }
    clean().await?;
    assert!(count > 400, "only {count} requests were compared");
    let shown = different.iter().take(12).cloned().collect::<Vec<_>>().join("\n");
    assert!(different.is_empty(), "{} of {count} differ:\n{shown}", different.len());
    Ok(())
}

/// The number of searches alone does not limit what they hold.
#[laravel::test(app = on_the_clone)]
async fn the_oldest_search_goes_when_they_hold_too_many_offers(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    set_up_agencies().await?;
    desk::open_with(&app, &made_up::service_keeping(1000, 1).await?)?;
    let send = async |method, target: &str| {
        desk::request(&app, 9_000_001, method, &format!("/retail/v1/searches{target}")).await
    };
    let start = async || {
        let form = json!({"destination": "Dubai", "checkin": "2027-06-03", "checkout": "2027-06-05"});
        let started: Value = send("POST", "").await.body(form.to_string()).await.json();
        assert_ne!(started["total_hotels"], 0);
        format!("/{}", started["search_id"].as_str().unwrap())
    };

    let first = start().await;
    assert_eq!(send("GET", &first).await.await.status(), 200);
    let second = start().await;
    assert_eq!(send("GET", &first).await.await.status(), 404);
    assert_eq!(send("GET", &second).await.await.status(), 200);
    clean().await
}

/// The first answer has the hotels of the fast supplier. What an open page is told after that brings it to the same
/// hotels a poll finds in the end.
#[laravel::test(app = on_the_clone)]
async fn an_open_page_follows_a_search_to_its_end(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    set_up_agencies().await?;
    let service = desk::open(&app).await?;
    let supplier = |code, delay| made_up::MadeUp {
        code,
        account: 0,
        is_by_room: false,
        delay: Duration::from_secs(delay),
        rooms: Arc::default(),
    };
    let mut connections = Connections::default();
    connections.insert_main(1, Arc::new(supplier("iol", 0)));
    connections.insert_main(1, Arc::new(supplier("juniper", 2)));
    service.change(|setup| setup.connections = Arc::new(connections));
    let send = async |method, target: String| {
        desk::request(&app, 9_000_001, method, &format!("/retail/v1/searches{target}")).await
    };

    let form = json!({"destination": "Dubai", "checkin": "2027-06-03", "checkout": "2027-06-05"});
    let first: Value = send("POST", String::new()).await.body(form.to_string()).await.json();
    assert_eq!(first["complete"], false);
    let (id, seen) = (
        first["search_id"].as_str().unwrap(),
        first["revision"].as_u64().unwrap(),
    );
    let events = send("GET", format!("/{id}/events")).await.await;
    assert!(events.header("content-type").unwrap().starts_with("text/event-stream"));
    assert_eq!(events.header("cache-control"), Some("no-cache"));
    let text = events.text();
    let events: Vec<(&str, Value)> = text
        .split("\n\n")
        .filter(|event| event.contains("data: "))
        .map(|event| {
            let field = |name| event.lines().find_map(|line| line.strip_prefix(name)).unwrap();
            let data: Value = serde_json::from_str(field("data: ")).unwrap();
            assert_eq!(field("id: "), data["revision"].to_string());
            (field("event: "), data)
        })
        .collect();
    let (name, mut page) = events[0].clone();
    assert_eq!(name, "snapshot");
    assert!(events.len() > 1, "nothing was told after the first answer");
    for (name, update) in &events[1..] {
        assert_eq!(*name, "update");
        let mut hotels: HashMap<String, Value> = HashMap::new();
        let known = page["hotels"].as_array().unwrap();
        for hotel in known.iter().chain(update["hotels"].as_array().unwrap()) {
            hotels.insert(hotel["property_id"].as_str().unwrap().to_owned(), hotel.clone());
        }
        for gone in update["removed"].as_array().unwrap() {
            hotels.remove(gone.as_str().unwrap());
        }
        let order = update["order"].as_array().unwrap().iter();
        page["hotels"] = order.map(|id| hotels.remove(id.as_str().unwrap()).unwrap()).collect();
        assert!(hotels.is_empty());
        for field in [
            "revision",
            "complete",
            "partial",
            "total_hotels",
            "suppliers_answered",
            "elapsed_ms",
        ] {
            page[field] = update[field].clone();
        }
    }

    let last: Value = send("GET", format!("/{id}?after={seen}")).await.await.json();
    assert_eq!(last["complete"], true);
    assert!(last["total_hotels"].as_u64() > first["total_hotels"].as_u64());
    assert_eq!(page, last);
    clean().await
}

/// The agencies of the recording, with the settings of the retail site as they are.
async fn set_up_agencies() -> laravel::Result<()> {
    clean().await?;
    for step in steps().take_while(|step| step.user == 0) {
        if !step.request.contains("retail_settings") {
            run(&step.request).await?;
        }
    }
    Ok(())
}

fn steps() -> impl Iterator<Item = Step> {
    desk::lines("retail_search/searches.jsonl.gz")
}

/// A search without its hotels, and the hotels.
fn split(answer: &str) -> (String, Vec<String>) {
    let (head, hotels) = answer.split_once("\"hotels\":").unwrap();
    let hotels: Vec<Box<RawValue>> = serde_json::from_str(hotels.trim_end().strip_suffix('}').unwrap()).unwrap();
    (
        head.to_owned(),
        hotels.iter().map(|hotel| hotel.get().to_owned()).collect(),
    )
}

fn print(hotel: &str) -> String {
    let id: Value = serde_json::from_str(hotel).unwrap();
    let print = hex::encode(&Sha256::digest(hotel)[..6]);
    format!("{} {print}", id["property_id"].as_str().unwrap())
}

/// The fields of an event can come in any order. Go writes its data last.
fn data_last(answer: &str) -> String {
    if !answer.starts_with("event: ") {
        return answer.to_owned();
    }
    let mut lines: Vec<&str> = answer.trim_end().lines().collect();
    lines.sort_by_key(|line| line.starts_with("data: "));
    lines.join("\n")
}

/// The session of a search once the search has ended.
async fn kept_of(log: &SessionLog, id: &str, mut masked: impl FnMut(&str) -> String) -> laravel::Result<Log> {
    let store = log.0.as_ref().unwrap();
    for _ in 0..2000 {
        store.flush().await;
        let id = SessionId::parse(id).unwrap();
        let Some(session) = store.find(&id).await? else {
            continue;
        };
        let mut entries = BTreeMap::new();
        for entry in store.entries(&session).await? {
            if entry.name.starts_with("fanout:") {
                continue;
            }
            let is_note = !entry.kind.starts_with("client_");
            let meta = if is_note {
                json!(entry.meta).to_string()
            } else {
                "null".to_owned()
            };
            let meta = comparable(&masked(&meta));
            entries.insert(format!("{} {}", entry.kind, masked(&entry.name)), meta);
        }
        let ended = entries.get("note retail_search");
        let wanted = if ended.is_some_and(|note| note.contains("\"failed\":true")) {
            3
        } else {
            4
        };
        if ended.is_some() && entries.len() == wanted {
            return Ok(Log {
                kind: session.kind.to_string(),
                owner: session.principal.clone(),
                client: session.client_id.clone(),
                organization: session.organization_id,
                steps: session.steps,
                summary: comparable(&masked(&json!(session.summary).to_string())),
                entries,
            });
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    panic!("the session {id} does not end");
}

async fn clean() -> laravel::Result<()> {
    desk::script(concat!(
        include_str!("../parity/goldens/retail_bookings/clean.sql"),
        include_str!("../parity/goldens/retail_search/clean.sql")
    ))
    .await
}
