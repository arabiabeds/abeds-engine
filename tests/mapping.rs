//! Which hotels, rooms and destinations of our suppliers operators say are the same, compared with the Go service. See
//! `parity/goldens/mapping`. Needs the clone `abeds_catalogue`: see `parity/goldens/catalogue`.

mod desk;
#[path = "../crates/search/tests/golden/mod.rs"]
#[allow(dead_code)]
mod golden;
#[path = "../crates/search/tests/made_up/mod.rs"]
mod made_up;
#[path = "desk/portal.rs"]
mod portal;
#[path = "desk/post.rs"]
mod post;

use app::services::mapping::count_when_due;
use laravel::db;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

use crate::portal::{ask, clean, compare, cookie, set_up};

/// The tests use the same rows, so they take turns.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const ROWS: &str = include_str!("../parity/goldens/mapping/rows.sql");
const HEADER: &str = "entity_type,supplier_a,code_a,supplier_b,code_b,hotel_code_a,hotel_code_b,action,note\n";

const MOMENT: &str = include_str!("../parity/goldens/mapping/recorded_at");

fn on_the_clone() -> Application {
    portal::app_at(MOMENT)
}

/// The application of a deployment that maps nothing.
fn without_mapping() -> Application {
    let builder = portal::builder_at(MOMENT);
    post::keep_letters(builder.with_env("ENABLED_MODULES", "content,geography,search,booking"))
}

async fn open(app: &Application) -> laravel::Result<()> {
    set_up(app).await?;
    desk::script(include_str!("../parity/goldens/mapping/setup.sql")).await
}

/// What an operator is told at an address of the workbench.
async fn operate(app: &Application, request: &str, body: &Value) -> (u16, Value) {
    let (method, target) = request.split_once(' ').unwrap();
    let request = format!("{method} /internal/v1/mapping{target}");
    ask(app, &cookie("parity-operator", None), &request, body).await
}

async fn look(app: &Application, target: &str) -> Value {
    let (status, answer) = operate(app, &format!("GET {target}"), &Value::Null).await;
    assert_eq!(status, 200, "{target}: {answer}");
    answer
}

async fn decide(app: &Application, proposal: i64, action: &str) -> (u16, Value) {
    let request = format!("POST /proposals/{proposal}/decide");
    operate(app, &request, &json!({"action": action})).await
}

/// Status and decider of a pair.
async fn state(proposal: i64) -> laravel::Result<(String, String)> {
    let state = db::query!(
        "SELECT status, coalesce(decided_by, '') AS decided_by FROM own_portal.mapping_proposals WHERE id = {proposal}"
    );
    Ok(state.select_one_as().await?.unwrap())
}

async fn count(sql: &str) -> laravel::Result<i64> {
    let count = db::default_connection()?.query(db::AssertSqlSafe(sql.to_owned()));
    Ok(count.scalar().await?.unwrap())
}

fn message(answer: &Value) -> &str {
    answer["error"]["message"].as_str().unwrap_or_default()
}

#[laravel::test(app = on_the_clone)]
async fn operators_map_the_suppliers_as_in_the_go_service(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    let (steps, _) = compare(&app, "mapping/requests.jsonl.gz", ROWS).await?;
    assert!(steps >= 1500, "{steps} steps");
    Ok(())
}

#[laravel::test(app = on_the_clone)]
async fn the_mapping_is_counted_as_in_the_go_service(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    let newest = "SELECT max(id) FROM own_portal.mapping_stats";
    count_when_due().await?;
    let counted = count(newest).await?;
    count_when_due().await?;
    let is_counted_once = count(newest).await? == counted;
    let mut found = serde_json::Map::new();
    for entity in ["hotel", "room"] {
        let mut stats = look(&app, &format!("/stats?entity={entity}")).await;
        let mut suppliers = stats["suppliers"].take();
        // Those of the clone are not written down.
        let all = suppliers.as_array_mut().unwrap();
        all.retain(|supplier| supplier["name"].as_str().unwrap().starts_with("Parity "));
        found.insert(
            entity.to_owned(),
            json!({
                "mapped": stats["mapped"],
                "pending_high": stats["pending_high"],
                "unmatched": stats["unmatched"],
                "suppliers": suppliers,
            }),
        );
    }
    clean().await?;
    assert!(is_counted_once);
    let go: Value = serde_json::from_str(include_str!("../parity/goldens/mapping/counted.json")).unwrap();
    golden::assert_none(&golden::differences(&go, &found.into()));
    Ok(())
}

/// What the page writes beside a filter is how many pairs that filter leaves. Of the members it says only the strongest
/// thing there is to say about a pair, as Go does, so there it holds for the strongest alone.
#[laravel::test(app = on_the_clone)]
async fn every_facet_says_how_many_pairs_its_filter_has(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    let facets = look(&app, "/proposals?limit=1").await["facets"].take();
    let mut found = Vec::new();
    for (facet, filter) in [
        ("legs", "leg"),
        ("classes", "class"),
        ("mutual", "mutual"),
        ("members", "members"),
    ] {
        for (name, expected) in facets[facet].as_object().unwrap() {
            if facet == "members" && name != "veto" {
                continue;
            }
            let total = look(&app, &format!("/proposals?limit=1&{filter}={name}")).await["total"].take();
            if total != *expected {
                found.push(format!(
                    "{filter}={name}: {expected} beside the filter, {total} in the list"
                ));
            }
        }
    }
    clean().await?;
    golden::assert_none(&found);
    Ok(())
}

/// The Go service takes everything but "accept" for a rejection, and rejections of pairs that are not there.
#[laravel::test(app = on_the_clone)]
async fn a_word_that_is_no_decision_decides_nothing(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    let (misspelt, answer) = decide(&app, 9_000_001, "acept").await;
    let (empty, _) = operate(&app, "POST /proposals/9000001/decide", &json!({})).await;
    let pair = state(9_000_001).await?;
    let (missing, _) = decide(&app, 8_999_999, "reject").await;
    clean().await?;
    assert_eq!((misspelt, empty, missing), (400, 400, 404));
    assert_eq!(answer["error"]["field"], "action");
    assert_eq!(pair, ("pending".to_owned(), String::new()));
    Ok(())
}

/// The Go service writes the second decision over the first one, also that a merged pair is rejected.
#[laravel::test(app = on_the_clone)]
async fn what_is_decided_stays_as_it_was_decided(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    let (_, first) = decide(&app, 9_000_001, "accept").await;
    let owner = cookie("parity-owner", Some(9_000_004));
    let accept = "POST /internal/v1/mapping/proposals/9000001/decide";
    let (again, second) = ask(&app, &owner, accept, &json!({"action": "accept"})).await;
    let (late, refusal) = ask(&app, &owner, accept, &json!({"action": "reject"})).await;
    let merged = state(9_000_001).await?;
    let (_, rejected) = decide(&app, 9_000_002, "reject").await;
    let reject = "POST /internal/v1/mapping/proposals/9000002/decide";
    let (_, still_rejected) = ask(&app, &owner, reject, &json!({"action": "reject"})).await;
    clean().await?;
    assert_eq!((&first["merged"], &first["members_moved"]), (&json!(true), &json!(1)));
    let stored = json!({
        "id": 9_000_001, "status": "accepted", "decided_by": "parity-operator",
        "merged": false, "survivor_id": "", "absorbed_id": "", "members_moved": 0,
    });
    assert_eq!((again, second), (200, stored));
    assert_eq!(late, 409, "{refusal}");
    assert_eq!(merged, ("accepted".to_owned(), "parity-operator".to_owned()));
    assert_eq!(rejected, still_rejected);
    Ok(())
}

/// The Go service says that such a pair is accepted, and merges nothing.
#[laravel::test(app = on_the_clone)]
async fn a_pair_leaves_the_queue_when_one_of_the_two_is_gone(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    // Hotel 2 goes into 1 and 6 into 5. What was found about 2 is out of date then.
    desk::run(
        "INSERT INTO own_portal.mapping_proposals (id, entity_type, id_a, id_b, score, signals) OVERRIDING SYSTEM VALUE VALUES
             (9000601, 'hotel', 'H9000000002', 'H9000000005', 0.97, '[]'),
             (9000602, 'hotel', 'H9000000002', 'H9000000006', 0.97, '[]')",
    )
    .await?;
    let (_, first) = decide(&app, 9_000_001, "accept").await;
    let (one_is_gone, answer) = decide(&app, 9_000_601, "accept").await;
    let (_, second) = decide(&app, 9_000_003, "accept").await;
    let (both_are_gone, _) = decide(&app, 9_000_602, "accept").await;
    let states = [state(9_000_601).await?, state(9_000_602).await?];
    clean().await?;
    assert_eq!(first["absorbed_id"], "H9000000002");
    assert_eq!(second["absorbed_id"], "H9000000006");
    assert_eq!((one_is_gone, both_are_gone), (409, 404), "{answer}");
    let retired = ("superseded".to_owned(), "parity-operator".to_owned());
    assert_eq!(states, [retired.clone(), retired]);
    Ok(())
}

/// The Go service asks for the best page again and again. When a page is full of pairs that cannot be merged, it goes no
/// further.
#[laravel::test(app = on_the_clone)]
async fn accepting_everything_accepts_everything_that_can_be_merged(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    // The best pairs of the queue are those that cannot be merged: both have a hotel of the first supplier. Of one pair a
    // hotel is gone.
    desk::run("UPDATE own_portal.mapping_proposals SET score = 1 WHERE id < 9000241 AND (id - 9000000) % 9 = 0")
        .await?;
    desk::run("UPDATE own_portal.mapping_proposals SET id_b = 'H8999999999' WHERE id = 9000001").await?;
    let form = json!({"min_score": 0.5, "limit": 15});
    let (mut accepted, mut skipped, mut pages) = (0, 0, 0);
    let remaining = loop {
        let (status, page) = operate(&app, "POST /proposals/accept-all", &form).await;
        assert_eq!((status, &page["failed"]), (200, &json!(0)));
        skipped += page["skipped"].as_i64().unwrap();
        pages += 1;
        match page["accepted"].as_i64().unwrap() {
            0 => break page["remaining"].as_i64().unwrap(),
            count => accepted += count,
        }
    };
    let two_of_one_supplier = count(
        "SELECT count(*) FROM (
             SELECT 1 FROM own_portal.hotel_members m JOIN own_portal.properties p USING (property_id)
             WHERE property_id LIKE 'parity-%' GROUP BY m.hotel_id, p.supplier_id HAVING count(*) > 1
         ) twice",
    );
    let two_of_one_supplier = two_of_one_supplier.await?;
    let (without_hotel, _) = state(9_000_001).await?;
    clean().await?;
    assert_eq!((accepted, skipped, remaining, pages), (199, 21, 20, 15));
    assert_eq!(without_hotel, "superseded");
    assert_eq!(two_of_one_supplier, 0);
    Ok(())
}

/// The Go service judges the last hotel of a run by the rooms that the limit leaves of it, and fails on a supplier
/// without a code.
#[laravel::test(app = on_the_clone)]
async fn a_run_judges_a_hotel_by_all_of_its_rooms(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    let run = |query: &'static str| {
        let app = &app;
        async move { operate(app, &format!("POST /rooms/proposals/run?{query}"), &Value::Null).await }
    };
    // The first hotel has two rooms, and the next one more than one.
    let (one, refusal) = run("limit=1").await;
    let (_, two) = run("limit=2").await;
    let (_, three) = run("limit=3").await;
    let (without_code, found) = run("hotel_id=H9000000010").await;
    clean().await?;
    assert_eq!((one, &refusal["error"]["field"]), (400, &json!("limit")));
    assert!(message(&refusal).contains("H0000000000"), "{refusal}");
    assert_eq!(two["total_candidates"], 2);
    assert_eq!(three, two);
    assert_eq!(without_code, 200);
    assert!(found["total_candidates"].as_i64().unwrap() > 4, "{found}");
    Ok(())
}

/// A list as a spreadsheet program saves it. The Go service finds a room in whatever hotel has its code, takes every
/// action for a merge, and passes over the destinations without a word.
#[laravel::test(app = on_the_clone)]
async fn a_list_is_read_as_it_was_meant(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    let upload = |csv: String| {
        let app = &app;
        async move { operate(app, "POST /imports", &json!({"csv": csv})).await }
    };
    let lines = [
        "room,parity-one,P1-4-1,parity-three,P1-4-1,P1-4,P1-4,,",
        "room,parity-one,P1-5-2,parity-three,P3-5-2,P1-5,P3-5,link,",
        "room,parity-one,P1-5-2,parity-three,P3-5-2,P1-9,P3-5,link,",
        "",
        "region,parity-two,Z-1,parity-one,T-1,,,,\"two\nlines\"",
        "hotel,parity-one,P1-1,parity-two,P2-1b,,,,",
        ",,,,,,,,",
        "hotel,parity-two,P2-1b,parity-one,P1-1,,,,the same once more",
    ];
    let (status, list) = upload(format!("\u{feff}{HEADER}{}\r\n", lines.join("\r\n"))).await;
    let import = list["import_id"].as_i64().unwrap();
    let (committed, commit) = operate(&app, &format!("POST /imports/{import}/commit"), &Value::Null).await;
    let place = "SELECT count(DISTINCT destination_id) FROM own_portal.destination_members
                 WHERE region_id IN ('parity-z001', 'parity-t001')";
    let place = count(place).await?;
    let mut refusals = Vec::new();
    for line in [
        "hotel,parity-one,P1-1,parity-two,P2-1b,,,unlink,".to_owned(),
        format!("hotel,parity-one,{},parity-two,P2-1b,,,,", "1".repeat(129)),
    ] {
        let (status, answer) = upload(format!("{HEADER}{line}\n")).await;
        refusals.push(format!("{status} {}", message(&answer)));
    }
    clean().await?;
    assert_eq!(status, 201, "{list}");
    let rows = list["rows"].as_array().unwrap().iter();
    let verdicts: Vec<_> = rows
        .map(|row| (row["line_no"].as_i64().unwrap(), row["verdict"].as_str().unwrap()))
        .collect();
    assert_eq!(
        verdicts,
        [
            (2, "not_found_b"),
            (3, "ok"),
            (4, "not_found_a"),
            (6, "ok"),
            (8, "ok"),
            (10, "duplicate_in_file")
        ]
    );
    assert_eq!((committed, &commit["applied_merges"]), (200, &json!(3)), "{commit}");
    assert_eq!(place, 1);
    assert_eq!(
        refusals,
        [
            "400 line 2: unknown action \"unlink\"; the only one is \"link\"",
            "400 line 2: code_a must be at most 128 characters"
        ]
    );
    Ok(())
}

/// The Go service does not say which line it is, and fails on the rooms of two hotels.
#[laravel::test(app = on_the_clone)]
async fn a_list_that_cannot_be_merged_as_a_whole_names_the_line(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    let mut answers = Vec::new();
    for second in [
        "hotel,parity-one,P1-18,parity-two,P2-18b,,,,",
        "room,parity-one,P1-2-1,parity-two,P2-2b-1,P1-2,P2-2b,,",
    ] {
        let csv = format!("{HEADER}hotel,parity-one,P1-1,parity-two,P2-1b,,,,\n{second}\n");
        let (_, list) = operate(&app, "POST /imports", &json!({"csv": csv})).await;
        let commit = format!("POST /imports/{}/commit", list["import_id"]);
        let (status, answer) = operate(&app, &commit, &Value::Null).await;
        answers.push(format!("{} {status} {}", list["summary"]["ok"], message(&answer)));
    }
    let merges = count("SELECT count(*) FROM own_portal.canonical_merges WHERE id >= 9000000").await?;
    let uploaded = "SELECT count(*) FROM own_portal.mapping_imports WHERE id >= 9000000 AND status = 'uploaded'";
    let uploaded = count(uploaded).await?;
    clean().await?;
    assert_eq!(
        answers,
        [
            "2 409 line 3: both hotels already carry a member of the same supplier; a hotel cannot hold two rows of one \
             supplier; nothing was applied",
            "2 422 line 3: this pair cannot be merged as it stands; merge the parent hotels first; nothing was applied",
        ]
    );
    assert_eq!((merges, uploaded), (0, 2));
    Ok(())
}

/// A double click. The Go service leaves an empty hotel behind, and merges a list twice.
#[laravel::test(app = on_the_clone)]
async fn what_is_asked_twice_at_once_happens_once(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    let property = json!({"property_id": "parity-p3000011", "reason": "another house"});
    let detach = || operate(&app, "POST /detach", &property);
    let ((first, _), (second, _)) = tokio::join!(detach(), detach());
    let mut detached = [first, second];
    detached.sort_unstable();

    let csv = format!("{HEADER}hotel,parity-one,P1-2,parity-two,P2-2b,,,,\n");
    let (_, list) = operate(&app, "POST /imports", &json!({"csv": csv})).await;
    let request = format!("POST /imports/{}/commit", list["import_id"]);
    let commit = || operate(&app, &request, &Value::Null);
    let ((first, _), (second, _)) = tokio::join!(commit(), commit());
    let mut committed = [first, second];
    committed.sort_unstable();

    let accept = || decide(&app, 9_000_003, "accept");
    let ((_, first), (_, second)) = tokio::join!(accept(), accept());
    let merged = [first, second].iter().filter(|answer| answer["merged"] == true).count();

    let empty = "SELECT count(*) FROM own_portal.hotels h WHERE hotel_id LIKE 'H9%'
                 AND NOT EXISTS (SELECT 1 FROM own_portal.hotel_members m WHERE m.hotel_id = h.hotel_id)";
    let empty = count(empty).await?;
    let merges = count("SELECT count(*) FROM own_portal.canonical_merges WHERE id >= 9000000").await?;
    clean().await?;
    assert_eq!(detached, [200, 422]);
    assert_eq!(committed, [200, 400]);
    assert_eq!(merged, 1);
    assert_eq!((empty, merges), (0, 2));
    Ok(())
}

/// The corrections of the map stay: the search needs them, whoever maps the suppliers.
#[laravel::test(app = without_mapping)]
async fn a_deployment_without_the_module_has_no_workbench(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    let operator = cookie("parity-operator", None);
    let mut answers = Vec::new();
    for target in [
        "mapping/proposals",
        "mapping/stats",
        "mapping/taxes",
        "geography/regions?q=parity",
    ] {
        let request = format!("GET /internal/v1/{target}");
        answers.push(
            portal::request(&app, &operator, &request, &Value::Null)
                .await
                .status()
                .as_u16(),
        );
    }
    clean().await?;
    assert_eq!(answers, [404, 404, 404, 200]);
    Ok(())
}
