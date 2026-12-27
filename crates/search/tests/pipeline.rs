//! Whole searches on real hotel content, compared with the Go service on the same database: see
//! `parity/goldens/search`. Needs the clone `abeds_catalogue`: see `parity/goldens/catalogue`.

mod golden;
mod made_up;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use abeds_db::supplier_access::{AccountBinding, ClientRule, Subject, SupplierAccess};
use abeds_foundation::error::Code;
use abeds_foundation::seal::Sealer;
use abeds_search::access::AccessRules;
use abeds_search::fanout::Budget;
use abeds_search::request::{Draft, Request};
use abeds_search::{Audience, Connections, Kept, Outcome, SearchService, Seeker};
use abeds_sessionlog::{Kind, NewSession, Recorder, Store};
use futures_util::{StreamExt as _, stream};
use jiff::Timestamp;
use jiff::civil::{Date, date};
use laravel::db;
use laravel::db::DatabaseManager;
use laravel::{Application, Result};
use made_up::{MadeUp, app, rooms_by_property, service};
use serde::Deserialize;
use serde_json::{Value, json};

#[laravel::test(app = app)]
async fn a_search_answers_like_the_go_service() -> Result<()> {
    let mut lines = golden::lines::<Value>("pipeline.jsonl.gz").into_iter();
    let today: Date = lines.next().unwrap()["today"].as_str().unwrap().parse()?;
    let service = service().await?;
    let cases = lines.map(|line| serde_json::from_value::<Case>(line).unwrap());
    let found = stream::iter(cases).map(|case| {
        let service = service.clone();
        async move { case.differences(&service, today).await }
    });
    let found: Vec<Vec<String>> = found.buffer_unordered(8).collect().await;
    golden::assert_none(&found.concat());
    Ok(())
}

/// The pages before the last one say that something is missing. The last one is the answer of an
/// ordinary search, although some suppliers were asked in steps.
#[laravel::test(app = app)]
async fn a_stream_ends_with_the_ordinary_answer() -> Result<()> {
    let mut lines = golden::lines::<Value>("pipeline.jsonl.gz").into_iter();
    let today: Date = lines.next().unwrap()["today"].as_str().unwrap().parse()?;
    let service = service().await?;
    let cases = lines.map(|line| serde_json::from_value::<Case>(line).unwrap());
    let (mut found, mut early) = (Vec::new(), 0);
    for case in cases.filter(|case| !case.keeps).take(120) {
        let Some((seeker, request)) = case.ask(&case.steps[0], "", today) else {
            continue;
        };
        let budget = Budget::for_stream(Duration::from_secs(8));
        let mut stream = service.stream(seeker, request, moment(today), budget);
        let (mut last, mut number) = (None, 0);
        while let Some(revision) = stream.next().await {
            if let Ok(revision) = &revision {
                assert!(revision.number > number);
                number = revision.number;
                if !revision.is_complete {
                    assert!(revision.outcome.answer().await.partial_results);
                    assert!(revision.suppliers_answered < revision.suppliers_total);
                    early += 1;
                }
            }
            last = Some(revision);
        }
        let rust = match last.unwrap() {
            Ok(revision) => {
                assert_eq!(revision.suppliers_answered, revision.suppliers_total);
                answer(&service, &case.tenant, &revision.outcome).await
            }
            Err(error) => json!(error),
        };
        found.extend(case.compare(&case.steps[0], &rust));
    }
    golden::assert_none(&found);
    assert!(early > 0);
    Ok(())
}

/// The log says how many hotels were found and which kept search answered. A stream says it once.
#[laravel::test(app = app)]
async fn a_search_is_noted_in_the_session_log(app: Application) -> Result<()> {
    let directory = tempfile::tempdir()?;
    let databases = app.resolve::<DatabaseManager>().await.into();
    let sealer = Sealer::new("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=")?;
    let log = Store::open(
        databases,
        sealer,
        abeds_sessionlog::store::Settings::new(directory.path()),
    )
    .await?;
    let session = NewSession {
        kind: Kind::Shopping,
        principal: "portal:op".to_owned(),
        client_id: String::new(),
        organization_id: 1,
    };
    let recorder = Recorder::new(log.clone(), session);
    let service = service().await?;
    let today = date(2026, 12, 24);
    let request = |limit| {
        let body = json!({"checkin": "2027-06-01", "checkout": "2027-06-03", "region_id": "178043", "limit": limit});
        Draft::from_json(body.to_string().as_bytes())
            .unwrap()
            .check(today)
            .unwrap()
    };
    let seeker = |reuse: &str| Seeker {
        tenant: "portal:op".to_owned(),
        organization_id: Some(1),
        sees_suppliers: true,
        audience: Audience::Operator,
        kept: Some(Kept {
            owner: "portal:op".to_owned(),
            reuse: reuse.to_owned(),
        }),
        image_links: None,
        recorder: Some(recorder.clone()),
    };

    let first = service.search(seeker(""), request(2), moment(today)).await?;
    let total = first.answer().await.total_matched;
    let run = first.run.clone().unwrap();
    let second = service.search(seeker(&run.id), request(3), moment(today)).await?;
    let answer = second.answer().await;
    let budget = Budget::for_stream(Duration::from_secs(8));
    let mut stream = service.stream(seeker(&run.id), request(1), moment(today), budget);
    while let Some(revision) = stream.next().await {
        revision?.outcome.answer().await;
    }

    let id = &answer.properties[0].rooms[0].rates[0].offer_id;
    let offer = service.offer("portal:op", id, moment(today)).unwrap();
    assert_eq!(offer.search.session_id, recorder.id().await.as_str());
    log.flush().await;
    let session = log.find(&recorder.id().await).await?.unwrap();
    let entries = log.entries(&session).await?.into_iter();
    let noted = entries.filter(|entry| !entry.name.starts_with("fanout:"));
    let noted: Vec<_> = noted.map(|entry| (entry.name, json!(entry.meta))).collect();
    let kept = |reused| ("search_run".to_owned(), json!({"id": run.id, "reused": reused}));
    let selection = |returned| {
        let counts = json!({
            "best_rate_only": false,
            "properties_count": total,
            "returned_count": returned,
            "total_matched": total,
        });
        ("selection".to_owned(), counts)
    };
    assert_eq!(
        noted,
        [kept(false), selection(2), kept(true), selection(3), selection(1)]
    );
    Ok(())
}

/// Two organizations can have a supplier with the same code. Asking for the other one's hotels would
/// sell them on the wrong contract.
#[laravel::test(app = app)]
async fn a_supplier_of_another_organization_is_never_asked() -> Result<()> {
    let service = service().await?;
    let rooms = rooms_by_property().await?;
    service.change(|setup| {
        let mut connections = Connections::default();
        for organization_id in [1, 400] {
            let (code, account, rooms) = ("juniper", 0, rooms.clone());
            connections.insert_main(
                organization_id,
                Arc::new(MadeUp {
                    code,
                    account,
                    is_by_room: false,
                    delay: Duration::ZERO,
                    rooms,
                }),
            );
        }
        setup.connections = Arc::new(connections);
    });
    let hotels = async |organization_id| {
        let seeker = Seeker {
            organization_id: Some(organization_id),
            ..staff()
        };
        let found = service
            .search(seeker, request(json!({"region_id": "178043"})), noon())
            .await;
        found.unwrap().answer().await.total_matched
    };
    assert!(hotels(1).await > 0);
    assert_eq!(hotels(400).await, 0);
    Ok(())
}

/// A closed account means that there is nothing for this client, which is no outage.
#[laravel::test(app = app)]
async fn a_client_with_a_closed_account_finds_nothing() -> Result<()> {
    let service = service().await?;
    let only_expedia: String = db::query!(
        "SELECT m.hotel_id FROM own_portal.hotel_members m
         JOIN own_portal.properties p ON p.property_id = m.property_id
         JOIN own_portal.suppliers s ON s.id = p.supplier_id
         GROUP BY m.hotel_id HAVING bool_and(s.code = 'expedia') ORDER BY m.hotel_id LIMIT 1"
    )
    .scalar()
    .await?
    .unwrap();
    let closed: i64 = db::query!("SELECT id FROM own_portal.supplier_accounts WHERE NOT enabled ORDER BY id LIMIT 1")
        .scalar()
        .await?
        .unwrap();
    let binding = AccountBinding {
        subject: Subject::Client {
            api_key: "key-closed".to_owned(),
        },
        supplier_code: "expedia".to_owned(),
        account_id: closed,
    };
    let rules = SupplierAccess {
        accounts: vec![binding],
        ..Default::default()
    };
    service.change(|setup| setup.access = Some(Arc::new(AccessRules::new(&rules))));
    let seeker = Seeker {
        tenant: "key-closed".to_owned(),
        sees_suppliers: false,
        audience: Audience::Partner,
        ..staff()
    };
    let found = service
        .search(seeker, request(json!({"property_ids": [only_expedia]})), noon())
        .await;
    let found = found.unwrap_or_else(|error| panic!("{}", error.message));
    assert_eq!(found.answer().await.total_matched, 0);
    Ok(())
}

/// Nobody can sell when no supplier is connected. For a client whose rule leaves only such suppliers
/// that is not an outage: other clients may be served.
#[laravel::test(app = app)]
async fn a_missing_connection_is_an_outage_only_without_a_rule() -> Result<()> {
    let service = service().await?;
    let rule = ClientRule {
        api_key: "key-ruled".to_owned(),
        supplier_codes: vec!["expedia".to_owned()],
    };
    let rules = SupplierAccess {
        clients: vec![rule],
        ..Default::default()
    };
    service.change(|setup| {
        setup.connections = Arc::default();
        setup.access = Some(Arc::new(AccessRules::new(&rules)));
    });
    let search = async |tenant: &str| {
        let seeker = Seeker {
            tenant: tenant.to_owned(),
            sees_suppliers: false,
            audience: Audience::Partner,
            ..staff()
        };
        service
            .search(seeker, request(json!({"region_id": "178043"})), noon())
            .await
    };
    let found = search("key-ruled").await;
    let found = found.unwrap_or_else(|error| panic!("{}", error.message));
    assert_eq!(found.answer().await.total_matched, 0);
    assert_eq!(search("key-unknown").await.err().unwrap().code, Code::Internal);
    Ok(())
}

/// Without a price there is no winner whose content could be shown.
#[laravel::test(app = app)]
async fn a_hotel_without_a_price_shows_its_primary_property() -> Result<()> {
    let service = service().await?;
    let rooms = rooms_by_property().await?;
    service.change(|setup| {
        let (code, account) = ("juniper", 0);
        let mut connections = Connections::default();
        connections.insert_main(
            1,
            Arc::new(MadeUp {
                code,
                account,
                is_by_room: true,
                delay: Duration::ZERO,
                rooms,
            }),
        );
        setup.connections = Arc::new(connections);
    });
    // Once the primary property sells and another one comes first, and once only another one sells. That
    // one always has another name. The hotels are too many for one supplier call, because one of the
    // made-up calls may fail.
    for primary_sells in [true, false] {
        let primary: HashMap<String, String> = db::query!(
            "SELECT h.hotel_id, p.name FROM own_portal.hotels h
             JOIN own_portal.properties p ON p.property_id = h.primary_property_id
             JOIN own_portal.suppliers s ON s.id = p.supplier_id
             JOIN LATERAL (SELECT o.name, o.property_id FROM own_portal.hotel_members m
                           JOIN own_portal.properties o ON o.property_id = m.property_id
                           JOIN own_portal.suppliers os ON os.id = o.supplier_id
                           WHERE m.hotel_id = h.hotel_id AND ({primary_sells} OR os.code = 'juniper')
                           ORDER BY o.property_id LIMIT 1) other ON true
             WHERE (s.code = 'juniper') = {primary_sells} AND other.property_id <> h.primary_property_id
               AND p.name <> '' AND other.name <> p.name
             ORDER BY h.hotel_id LIMIT 150"
        )
        .select_as::<(String, String)>()
        .await?
        .into_iter()
        .collect();
        let ids: Vec<&String> = primary.keys().collect();
        let found = service
            .search(staff(), request(json!({"property_ids": ids})), noon())
            .await;
        let found = found.unwrap_or_else(|error| panic!("{}", error.message));
        let answer = found.answer().await;
        assert!(!answer.properties.is_empty());
        for hotel in &answer.properties {
            assert_eq!(hotel.total_amount, 0.0);
            assert_eq!(hotel.name, primary[hotel.property_id], "{}", hotel.property_id);
        }
    }
    Ok(())
}

/// A supplier's room id need not be unique. The room we know by it can be another hotel's, and
/// nothing of that room may stand beside this offer.
#[laravel::test(app = app)]
async fn a_room_of_another_hotel_describes_nothing() -> Result<()> {
    let service = service().await?;
    // A room for three with a king bed, in Manama.
    let elsewhere = "110471".to_owned();
    let rooms = rooms_by_property().await?;
    let rooms = rooms.keys().map(|id| (id.clone(), vec![elsewhere.clone()])).collect();
    service.change(|setup| {
        let mut connections = Connections::default();
        let supplier = MadeUp {
            code: "expedia",
            account: 0,
            is_by_room: false,
            delay: Duration::ZERO,
            rooms: Arc::new(rooms),
        };
        connections.insert_main(1, Arc::new(supplier));
        setup.connections = Arc::new(connections);
    });
    let found = service
        .search(staff(), request(json!({"destination": "Istanbul"})), noon())
        .await;
    let found = found.unwrap_or_else(|error| panic!("{}", error.message));
    let answer = found.answer().await;
    let mut shown = answer.properties.iter().flat_map(|hotel| &hotel.rooms).peekable();
    assert!(shown.peek().is_some());
    for room in shown {
        assert_eq!((room.max_occupancy, room.bed_summary, room.amenities.len()), (2, "", 0));
    }
    Ok(())
}

/// Rules that were never read must not look like no rules.
#[laravel::test(app = app)]
async fn a_client_cannot_search_without_the_rules() -> Result<()> {
    let service = service().await?;
    service.change(|setup| setup.access = None);
    let today = date(2026, 12, 24);
    let search = async |tenant: &str| {
        let body = br#"{"checkin": "2027-06-01", "checkout": "2027-06-03", "region_id": "178043"}"#;
        let request = Draft::from_json(body).unwrap().check(today).unwrap();
        let seeker = Seeker {
            tenant: tenant.to_owned(),
            organization_id: None,
            sees_suppliers: false,
            audience: Audience::Partner,
            kept: None,
            image_links: None,
            recorder: None,
        };
        service.search(seeker, request, moment(today)).await
    };
    let refusal = search("key-unknown").await.err().unwrap();
    assert_eq!(refusal.code, Code::Internal);
    assert_eq!(
        refusal.message,
        "supplier access rules are unavailable; check the server logs for details"
    );
    assert!(search("portal:op").await.is_ok());
    Ok(())
}

/// One of our own staff.
fn staff() -> Seeker {
    Seeker {
        tenant: "portal:op".to_owned(),
        organization_id: Some(1),
        sees_suppliers: true,
        audience: Audience::Operator,
        kept: None,
        image_links: None,
        recorder: None,
    }
}

fn request(place: Value) -> Request {
    let mut body = json!({"checkin": "2027-06-01", "checkout": "2027-06-03"});
    let fields = body.as_object_mut().unwrap();
    fields.extend(place.as_object().unwrap().clone());
    let draft = Draft::from_json(body.to_string().as_bytes()).unwrap();
    draft.check(date(2026, 12, 24)).unwrap()
}

fn noon() -> Timestamp {
    moment(date(2026, 12, 24))
}

#[derive(Deserialize)]
struct Case {
    tenant: String,
    organization_id: i64,
    reader: String,
    keeps: bool,
    steps: Vec<Step>,
}

#[derive(Deserialize)]
struct Step {
    request: String,
    /// Whether a kept search answered; nothing when none was kept.
    reused: Option<bool>,
    #[serde(default)]
    answer: Value,
    #[serde(default)]
    refusal: Value,
}

impl Case {
    /// `None` for a request that is refused before the search, which `requests.rs` compares.
    fn ask(&self, step: &Step, reuse: &str, today: Date) -> Option<(Seeker, Request)> {
        let mut request = Draft::from_json(step.request.as_bytes()).unwrap().check(today).ok()?;
        let sees_suppliers = self.reader == "operator";
        let seeker = Seeker {
            tenant: self.tenant.clone(),
            organization_id: Some(self.organization_id).filter(|&id| id != 0),
            sees_suppliers,
            audience: if self.reader == "partner" {
                Audience::Partner
            } else {
                Audience::of_portal_user(sees_suppliers, &request)
            },
            kept: self.keeps.then(|| Kept {
                owner: self.tenant.clone(),
                reuse: reuse.to_owned(),
            }),
            image_links: None,
            recorder: None,
        };
        request.best_rate_only |= self.reader == "partner";
        Some((seeker, request))
    }

    /// Runs the case, one request after the other.
    async fn differences(&self, service: &SearchService, today: Date) -> Vec<String> {
        let (mut found, mut run) = (Vec::new(), String::new());
        for step in &self.steps {
            let Some((seeker, request)) = self.ask(step, &run, today) else {
                assert_ne!(step.refusal, Value::Null);
                continue;
            };
            let rust = match service.search(seeker, request, moment(today)).await {
                Ok(outcome) => {
                    assert_eq!(outcome.run.as_ref().map(|run| run.reused), step.reused);
                    run = outcome.run.as_ref().map(|run| run.id.clone()).unwrap_or_default();
                    answer(service, &self.tenant, &outcome).await
                }
                Err(error) => json!(error),
            };
            found.extend(self.compare(step, &rust));
        }
        found
    }

    fn compare(&self, step: &Step, rust: &Value) -> Vec<String> {
        let go = if step.answer.is_null() {
            &step.refusal
        } else {
            &step.answer
        };
        let Self {
            tenant,
            organization_id,
            reader,
            ..
        } = self;
        let label = |difference| {
            format!(
                "{tenant} of {organization_id} as {reader}, {}: {difference}",
                step.request
            )
        };
        golden::differences(go, rust).into_iter().map(label).collect()
    }
}

/// The moment the clock of a case stands at.
fn moment(today: Date) -> Timestamp {
    format!("{today}T12:00:00Z").parse().unwrap()
}

/// An answer without what differs each time. Every id in it is one of ours, so it is looked up as a
/// quote does it and replaced by the supplier's.
async fn answer(service: &SearchService, tenant: &str, outcome: &Outcome) -> Value {
    let mut answer = serde_json::to_value(outcome.answer().await).unwrap();
    let fields = answer.as_object_mut().unwrap();
    fields.remove("search_run");
    fields["execution_time_ms"] = json!(0);
    fields["timings"] = json!({"resolve_ms": 0, "candidates_ms": 0, "fanout_ms": 0, "pricing_ms": 0, "filter_ms": 0});
    if let Some(Value::Array(timings)) = fields.get_mut("supplier_timings") {
        for timing in timings.iter_mut() {
            timing["duration_ms"] = json!(0);
        }
        let text = |timing: &Value, field| timing[field].as_str().unwrap_or_default().to_owned();
        timings.sort_by_key(|timing| text(timing, "supplier") + &text(timing, "error"));
    }
    replace_ids(&mut answer, &|id| {
        let live = service.offer(tenant, id, Timestamp::MIN);
        let live = live.unwrap_or_else(|| panic!("{id} is shown but cannot be quoted"));
        let found = live.found();
        match found.bed {
            0 => found.offer.rate_id.to_owned(),
            bed => format!("{}+{bed}", found.offer.rate_id),
        }
    });
    answer
}

/// Replaces every text that looks like an id of an offer.
fn replace_ids(value: &mut Value, supplier_id: &impl Fn(&str) -> String) {
    match value {
        Value::String(text) if text.len() == 32 && text.bytes().all(|byte| byte.is_ascii_hexdigit()) => {
            *text = supplier_id(text);
        }
        Value::Array(values) => values.iter_mut().for_each(|value| replace_ids(value, supplier_id)),
        Value::Object(fields) => fields.values_mut().for_each(|value| replace_ids(value, supplier_id)),
        _ => {}
    }
}
