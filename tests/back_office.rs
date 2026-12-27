//! What our own staff does in the back office, compared with the Go service: the bookings of everybody with their lines,
//! cancelled rooms, wishes, prices in dispute and pushes. See `parity/goldens/back_office`. Needs the clone
//! `abeds_catalogue`: see `parity/goldens/catalogue`.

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

use app::services::session_log::SessionLog;
use laravel::db;
use laravel::http::Method;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

use crate::desk::recorded::{Sessions, session};
use crate::portal::{SITE, ask, clean, compare, cookie, rows, set_up};

/// The tests use the same rows, so they take turns.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const ROWS: &str = include_str!("../parity/goldens/back_office/rows.sql");
const OFFICE: &str = "/internal/v1/backoffice";

/// Two bookings. The first has a line for two rooms, one that was replaced, and two rooms that nobody knows the end of.
const BOOKED: &str = r#"
INSERT INTO own_portal.bookings (booking_id, itinerary_id, client_id, property_id, checkin_date, checkout_date, status,
        total_amount, currency, customer_first_name, customer_last_name, customer_email, rooms)
    SELECT 'PARITY-' || name, 'PARITY-' || name, 'parity-one-limit', 'made-up', '2027-06-01', '2027-06-03', 'CONFIRMED',
        300, 'USD', 'Jane', 'Doe', 'jane@guest.example',
        '[{"room_index": 0, "adults": 2, "total_amount": 100, "refundable": true},
          {"room_index": 1, "adults": 2, "total_amount": 200, "refundable": true}]'
    FROM (VALUES ('ONE'), ('TWO')) AS names (name);
INSERT INTO own_portal.booking_lines (id, booking_id, line_number, supplier_id, supplier_code, status, is_active, room_count,
        cancellation_claim_id, cancellation_claimed_at, cost, cost_currency, cost_sar, cost_to_sar_rate, cost_usd,
        cost_to_usd_rate, cost_eur, cost_to_eur_rate)
    OVERRIDING SYSTEM VALUE
    SELECT id, booking_id, line, 9000001, 'parity_rapid', status, status = 'CONFIRMED', 2, claim,
        CASE WHEN claim IS NOT NULL THEN now() - interval '2 hours' END, 80, 'USD', 300, 3.75, 80, 1, 73.6, 0.92
    FROM (VALUES (9000011, 'PARITY-ONE', 1, 'CANCELLED', NULL),
        (9000012, 'PARITY-ONE', 2, 'CONFIRMED', '00000000-0000-4000-8000-000000000001'),
        (9000021, 'PARITY-TWO', 1, 'CONFIRMED', NULL)) AS lines (id, booking_id, line, status, claim);
INSERT INTO own_portal.booking_room_cancellations (id, booking_id, itinerary_id, line_id, room_index, status, claim_id,
        sale_amount, partner_refund, partner_penalty, currency, created_at, updated_at)
    OVERRIDING SYSTEM VALUE
    SELECT 9000011 + room, 'PARITY-ONE', 'PARITY-ONE', 9000012, room, 'unknown', '00000000-0000-4000-8000-000000000001',
        100, 100, 0, 'USD', now() - interval '2 hours', now() - interval '2 hours'
    FROM generate_series(0, 1) AS room;
"#;

fn on_the_clone() -> Application {
    portal::app_at(include_str!("../parity/goldens/back_office/recorded_at"))
}

async fn open(app: &Application) -> laravel::Result<()> {
    let search = set_up(app).await?;
    desk::script(include_str!("../parity/goldens/operator/suppliers.sql")).await?;
    desk::script(include_str!("../parity/goldens/back_office/setup.sql")).await?;
    let mut bookings = desk::bookings(&search)?;
    bookings.operations_mail = vec!["ops@parity.example".to_owned(), " OPS@parity.example".to_owned()];
    app.swap(bookings);
    Ok(())
}

#[laravel::test(app = on_the_clone)]
async fn operators_look_after_bookings_as_in_the_go_service(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    let (steps, _) = compare(&app, "back_office/bookings.jsonl.gz", ROWS).await?;
    assert!(steps >= 2600, "{steps} steps");
    Ok(())
}

/// The Go service fails on most of these, and writes a number over any line whose booking the address does not name.
#[laravel::test(app = on_the_clone)]
async fn what_no_table_takes_is_a_mistake_of_the_caller(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    desk::script(BOOKED).await?;
    let operator = cookie("parity-operator", None);
    let (long, code) = ("x".repeat(256), "x".repeat(65));
    let line = |field: &str, value: Value| {
        let mut line = json!({"from_line_id": 9_000_012, "supplier_code": "parity_rapid", "cost": 75});
        line[field] = value;
        line
    };

    let before = rows(ROWS).await?;
    let mut answers = Vec::new();
    for (request, body, status, field) in [
        ("PUT ONE/hcn", json!({"hcn": long}), 400, json!("hcn")),
        ("PUT ONE/lines/9000012/hcn", json!({"hcn": long}), 400, json!("hcn")),
        ("PUT TWO/lines/9000012/hcn", json!({"hcn": "H-1"}), 404, Value::Null),
        ("POST ONE/lines", line("cost", json!(1e12)), 400, json!("cost")),
        ("POST ONE/rebook", line("cost", json!(1e12)), 400, json!("cost")),
        ("POST ONE/rebook", line("room_id", json!(code)), 400, json!("room_id")),
        (
            "POST ONE/rebook",
            line("board_type", json!(code)),
            400,
            json!("board_type"),
        ),
        (
            "POST ONE/rebook",
            line("from_line_id", json!(9_000_011)),
            409,
            Value::Null,
        ),
    ] {
        let request = request.replacen(' ', &format!(" {OFFICE}/bookings/PARITY-"), 1);
        let (answered, answer) = ask(&app, &operator, &request, &body).await;
        answers.push((request, (answered, answer["error"]["field"].clone()), (status, field)));
    }
    let untouched = rows(ROWS).await? == before;
    clean().await?;
    for (request, ours, wanted) in answers {
        assert_eq!(ours, wanted, "{request}");
    }
    assert!(untouched);
    Ok(())
}

/// The Go service writes one room, whatever the old line was for.
#[laravel::test(app = on_the_clone)]
async fn a_replaced_line_is_for_as_many_rooms_as_before(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    desk::script(BOOKED).await?;
    let form = json!({"from_line_id": 9_000_021, "supplier_code": "parity_juniper", "cost": 75});
    let request = format!("POST {OFFICE}/bookings/PARITY-TWO/rebook");
    let (status, answer) = ask(&app, &cookie("parity-operator", None), &request, &form).await;
    clean().await?;
    assert_eq!((status, &answer["line"]["room_count"]), (200, &json!(2)), "{answer}");
    Ok(())
}

#[laravel::test(app = on_the_clone)]
async fn a_room_is_settled_once(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    let operator = cookie("parity-operator", None);
    let request = format!("POST {OFFICE}/bookings/PARITY-ONE/room-cancellations/9000011/settle");
    // Without a list a client hears about everything.
    desk::run("UPDATE own_portal.partner_webhook_subscriptions SET events = NULL WHERE client_id = 'parity-one-limit'")
        .await?;
    let (gone, stays) = (
        json!({"outcome": "cancelled", "note": "by phone"}),
        json!({"outcome": "not_cancelled", "note": "by e-mail"}),
    );
    for _ in 0..20 {
        desk::run("DELETE FROM own_portal.bookings WHERE booking_id IN ('PARITY-ONE', 'PARITY-TWO')").await?;
        desk::run("DELETE FROM own_portal.partner_webhook_deliveries WHERE client_id = 'parity-one-limit'").await?;
        desk::script(BOOKED).await?;

        let (one, other) = tokio::join!(
            ask(&app, &operator, &request, &gone),
            ask(&app, &operator, &request, &stays)
        );

        let told: Option<i64> =
            db::query!("SELECT count(*) FROM own_portal.partner_webhook_deliveries WHERE itinerary_id = 'PARITY-ONE'")
                .scalar()
                .await?;
        let mut statuses = [one.0, other.0];
        statuses.sort_unstable();
        assert_eq!(statuses, [200, 409], "{one:?} {other:?}");
        assert_eq!(told, Some(i64::from(one.0 == 200)));
    }
    clean().await
}

/// The bookings of real guests on the clone are counted too, so only what is new is compared.
#[laravel::test(app = on_the_clone)]
async fn the_first_page_counts_every_booking(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    let operator = cookie("parity-operator", None);
    let request = format!("GET {OFFICE}/stats");
    let (_, before) = ask(&app, &operator, &request, &Value::Null).await;
    desk::run(
        "INSERT INTO own_portal.bookings (booking_id, itinerary_id, client_id, property_id, checkin_date, checkout_date,
             status, total_amount, currency, customer_first_name, customer_last_name, customer_email, hcn)
         SELECT 'PARITY-S' || n, 'PARITY-S' || n, 'parity-one-limit', 'made-up', '2027-06-01', '2027-06-03', status, amount,
             currency, 'Jane', 'Doe', 'jane@guest.example', hcn
         FROM (VALUES (1, 'CONFIRMED', 10.5, 'XPA', ' '), (2, 'CONFIRMED', 1, 'XPA', 'H-1'), (3, 'CONFIRMED', 99, 'XPB', NULL),
             (4, 'CANCELLED', 7, 'XPA', NULL), (5, 'PENDING', 7, 'XPA', NULL), (6, 'BOOKING', 7, 'XPA', NULL),
             (7, 'FAILED', 7, 'XPA', NULL)) AS made_up (n, status, amount, currency, hcn)",
    )
    .await?;
    let (status, after) = ask(&app, &operator, &request, &Value::Null).await;
    clean().await?;

    assert_eq!(status, 200);
    let more = |name: &str| after[name].as_i64().unwrap() - before[name].as_i64().unwrap();
    let names = [
        "total_bookings",
        "confirmed_bookings",
        "cancelled_bookings",
        "pending_bookings",
        "unassigned_hcn_bookings",
        "recent_webhooks_24h",
    ];
    assert_eq!(names.map(more), [5, 3, 1, 1, 2, 0]);
    let volumes = after["currency_volumes"].as_array().unwrap().iter();
    let volumes: Vec<&Value> = volumes
        .filter(|volume| volume["currency"].as_str().unwrap().starts_with("XP"))
        .collect();
    let wanted = [
        json!({"currency": "XPB", "amount": 99, "count": 1}),
        json!({"currency": "XPA", "amount": 11.5, "count": 2}),
    ];
    assert_eq!(volumes, wanted.iter().collect::<Vec<_>>());
    Ok(())
}

#[laravel::test(app = on_the_clone)]
async fn a_platform_owner_sees_the_attempts_of_every_organization(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    desk::script(BOOKED).await?;
    let all: Option<i64> = db::query!("SELECT count(*) FROM own_portal.booking_room_cancellations")
        .scalar()
        .await?;
    let mut totals = Vec::new();
    for organization_id in [None, Some(9_000_004), Some(9_000_001)] {
        let owner = cookie("parity-owner", organization_id);
        let (_, answer) = ask(&app, &owner, &format!("GET {OFFICE}/room-cancellations"), &Value::Null).await;
        totals.push(answer["total"].as_i64());
    }
    clean().await?;
    assert_eq!(totals, [all, Some(2), Some(0)]);
    Ok(())
}

/// Two requests that name the same session are two steps of it.
#[laravel::test(app = on_the_clone)]
async fn what_is_done_with_a_booking_is_in_the_session_log(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    desk::script(BOOKED).await?;
    let log = app.resolve::<SessionLog>().await;
    let operator = cookie("parity-operator", None);
    let send = async |asked: &str, body: Value, named: &str| {
        let asked = asked.replacen(' ', &format!(" {OFFICE}/bookings/PARITY-"), 1);
        let response = portal::request(&app, &operator, &asked, &body)
            .header("x-abeds-session", named)
            .await;
        (
            response.status().as_u16(),
            response.header("x-abeds-session").unwrap_or_default().to_owned(),
        )
    };
    let verdict = json!({"outcome": "not_cancelled", "note": "by phone"});
    let line = json!({"from_line_id": 9_000_021, "supplier_code": "parity_juniper", "cost": 75});

    let (settled, office) = send("POST ONE/room-cancellations/9000012/settle", verdict, "").await;
    // A session that is not written yet cannot be gone on with.
    let mut written = Sessions::default();
    written.ended(&log, &office).await?;
    let (numbered, same) = send("PUT TWO/hcn", json!({"hcn": "H-1"}), &office).await;
    let (replaced, rebook) = send("POST TWO/rebook", line, "").await;
    let (dropped, cancellation) = send("DELETE ONE/lines/9000012", Value::Null, "").await;
    let (looked, unrecorded) = send("GET ONE", Value::Null, "").await;
    let by_program = app.request(Method::PUT, format!("{SITE}{OFFICE}/bookings/PARITY-ONE/confirm"));
    let by_program = by_program
        .header("authorization", "Bearer abeds_int_made-up-writes")
        .await;
    let program = by_program.header("x-abeds-session").unwrap_or_default().to_owned();

    for id in [&same, &rebook, &cancellation, &program] {
        written.ended(&log, id).await?;
    }
    let mut sessions = Vec::new();
    for id in [&office, &rebook, &cancellation, &program] {
        sessions.push(session(&log, id).await?);
    }
    clean().await?;
    assert_eq!(
        (settled, numbered, replaced, dropped, looked),
        (200, 200, 200, 200, 200)
    );
    assert_eq!((same, unrecorded.as_str()), (office, ""));
    let shown = sessions
        .iter()
        .map(|session| json!([session["kind"], session["client"], session["links"]]));
    let wanted = [
        json!(["backoffice", "", ["touched PARITY-ONE", "touched PARITY-TWO"]]),
        json!(["rebook", "", ["touched PARITY-TWO"]]),
        json!(["cancellation", "", ["touched PARITY-ONE"]]),
        json!(["backoffice", "internal-token:9000002", ["touched PARITY-ONE"]]),
    ];
    assert_eq!(shown.collect::<Vec<_>>(), wanted);
    let summary = json!({"room_cancellation_id": 9_000_012, "outcome": "not_cancelled", "room_index": 1});
    assert_eq!(sessions[0]["summary"], summary);
    Ok(())
}
