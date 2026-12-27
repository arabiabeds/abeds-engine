//! What the recordings of the Go service cannot show about bookings that exist: a test booking that is
//! remembered, and a booking that somebody else changes at the same moment. Needs the clone
//! `abeds_catalogue`: see `parity/goldens/catalogue`.

#[allow(dead_code, reason = "the other tests of bookings need more of it")]
mod counter;
#[allow(dead_code, reason = "the other tests of bookings need more of it")]
#[path = "../../search/tests/golden/mod.rs"]
mod golden;
#[path = "../../search/tests/made_up/mod.rs"]
mod made_up;
#[allow(dead_code, reason = "the tests of the search need more of it")]
mod shop;

use std::sync::Arc;
use std::time::Duration;

use counter::{Server, TURN, clean};
use jiff::Timestamp;
use laravel::{Application, Result, db, task};
use serde_json::{Value, json};
use tokio::sync::Notify;

const KEY: &str = "key-free";

async fn ask(server: &Server, method: &str, target: &str, key: &str, body: Value) -> (u16, Value) {
    let body = if body.is_null() {
        String::new()
    } else {
        body.to_string()
    };
    let (status, _, answer) = server.ask(method, target, key, body).await;
    (status, serde_json::from_str(&answer).unwrap())
}

/// A confirmed booking of [`KEY`], written straight into the table.
async fn booked(itinerary_id: &str) -> Result<()> {
    clean().await?;
    db::query!(
        "INSERT INTO own_portal.bookings
             (booking_id, itinerary_id, client_id, property_id, checkin_date, checkout_date, status, total_amount,
              customer_first_name, customer_last_name, customer_email, supplier_code)
         VALUES ('ABD-BKG-ALONE', {itinerary_id}, {KEY}, 'p1', '2027-02-01', '2027-02-03', 'CONFIRMED', 100,
                 'Jane', 'Doe', 'jane@guest.example', 'expedia')"
    )
    .insert()
    .await?;
    Ok(())
}

/// Returns once a query for a booking waits for a lock. The database shows only the beginning of a query,
/// which has no more than its columns.
async fn somebody_waits() -> Result<()> {
    for _ in 0..2000 {
        let waiting = db::query!(
            "SELECT count(*) FROM pg_stat_activity
             WHERE datname = current_database() AND wait_event_type = 'Lock' AND query LIKE '%booking_id%'"
        );
        if waiting.scalar::<i64>().await? > Some(0) {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    panic!("nobody waits for a lock");
}

#[laravel::test(app = made_up::app)]
async fn a_test_booking_of_several_rooms_is_remembered(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    let guest = json!({"first_name": "Jane", "last_name": "Doe", "email": "jane@guest.example"});

    for (rooms, is_remembered) in [(1, false), (2, true)] {
        let search = json!({
            "region_id": "178043", "checkin": "2027-06-01", "checkout": "2027-06-03", "limit": 20,
            "occupancies": vec![json!({"adults": 2}); rooms],
        });
        let (status, _, found) = server
            .ask("POST", "/client/v1/search/by-location", "key-test", search.to_string())
            .await;
        assert_eq!(status, 200, "{found}");
        // A rate of a supplier that prices all rooms together.
        let ids = counter::ID.find_iter(&found).map(|id| id.as_str());
        let mut whole = ids.filter(|id| {
            let live = server.shop.service.offer("key-test", id, Timestamp::MIN);
            live.is_some_and(|live| live.found().offer.supplier_code == "expedia")
        });
        let quote = json!({"rate_id": whole.next().unwrap()});
        let (status, quoted) = ask(&server, "POST", "/client/v1/bookings/quote", "key-test", quote).await;
        assert_eq!(status, 200, "{quoted}");
        let order = json!({"prebook_token": quoted["prebook_token"], "guest": guest});
        let (status, created) = ask(&server, "POST", "/client/v1/bookings", "key-test", order).await;
        assert_eq!(status, 201, "{created}");

        let target = format!("/client/v1/bookings/{}", created["itinerary_id"].as_str().unwrap());
        let (status, read) = ask(&server, "GET", &target, "key-test", Value::Null).await;
        assert_eq!(status, 200, "{read}");
        assert_eq!(read["itinerary_id"], created["itinerary_id"]);
        assert_eq!(
            read["property_name"] != "ArabiaBeds Sandbox Hotel",
            is_remembered,
            "{read}"
        );
        if is_remembered {
            assert_eq!(read["rooms"].as_array().unwrap().len(), 2);
            assert_eq!(read["total_amount"], created["booking"]["total_amount"]);
        }

        // A correction is answered, and forgotten.
        let change = json!({"special_instructions": "Late arrival"});
        let (status, updated) = ask(&server, "PUT", &target, "key-test", change).await;
        assert_eq!(status, 200, "{updated}");
        assert!(updated.to_string().contains("Late arrival"), "{updated}");
        let (_, again) = ask(&server, "GET", &target, "key-test", Value::Null).await;
        assert!(!again.to_string().contains("Late arrival"), "{again}");

        // For a live key it does not exist.
        let (status, _) = ask(&server, "GET", &target, KEY, Value::Null).await;
        assert_eq!(status, 404);
    }
    Ok(())
}

#[laravel::test(app = made_up::app)]
async fn corrections_at_the_same_moment_are_all_kept(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    booked("10999000001").await?;

    for round in 0..20 {
        let phone = json!({"guest": {"phone": format!("+90 {round}")}});
        let name = json!({"guest": {"first_name": format!("Jane {round}")}});
        let wish = json!({"special_instructions": format!("Floor {round}")});
        let target = "/client/v1/bookings/10999000001";
        let (a, b, c) = tokio::join!(
            ask(&server, "PUT", target, KEY, phone),
            ask(&server, "PUT", target, KEY, name),
            ask(&server, "PUT", target, KEY, wish)
        );
        assert_eq!([a.0, b.0, c.0], [200; 3]);
        let (_, read) = ask(&server, "GET", target, KEY, Value::Null).await;
        assert_eq!(read["guest"]["phone"], format!("+90 {round}"));
        assert_eq!(read["guest"]["first_name"], format!("Jane {round}"));
        assert_eq!(read["special_instructions"], format!("Floor {round}"));
    }
    clean().await
}

/// The booking is open when the correction begins, and cancelled before it is written.
#[laravel::test(app = made_up::app)]
async fn a_booking_cancelled_meanwhile_is_not_corrected(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    booked("10999000002").await?;

    let (is_locked, may_cancel) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let other = task::spawn({
        let (is_locked, may_cancel) = (is_locked.clone(), may_cancel.clone());
        async move {
            db::transaction(async |_| {
                db::query!("UPDATE own_portal.bookings SET status = 'CANCELLED' WHERE itinerary_id = '10999000002'")
                    .update()
                    .await?;
                is_locked.notify_one();
                may_cancel.notified().await;
                Ok(())
            })
            .await
        }
    });
    is_locked.notified().await;
    let change = json!({"guest": {"phone": "+90 1"}});
    let (answer, waited) = tokio::join!(
        ask(&server, "PUT", "/client/v1/bookings/10999000002", KEY, change),
        async {
            let waited = somebody_waits().await;
            may_cancel.notify_one();
            waited
        }
    );
    waited?;
    other.await.unwrap()?;

    assert_eq!(answer.0, 422, "{}", answer.1);
    let row = db::query!(
        "SELECT status, coalesce(customer_phone, '') FROM own_portal.bookings WHERE itinerary_id = '10999000002'"
    );
    let row: Option<(String, String)> = row.select_one_as().await?;
    assert_eq!(row, Some(("CANCELLED".to_owned(), String::new())));
    clean().await
}
