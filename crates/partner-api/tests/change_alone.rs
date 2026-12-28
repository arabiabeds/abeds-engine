//! What the recordings of the Go service cannot show about changes: two at a time, a cancellation in
//! between, a client that hangs up, and a request that nobody can be written about. Needs the clone
//! `abeds_catalogue`: see `parity/goldens/catalogue`.

#[allow(dead_code, reason = "the other tests of bookings need more of it")]
mod counter;
#[allow(dead_code, reason = "the other tests of bookings need more of it")]
#[path = "../../search/tests/golden/mod.rs"]
mod golden;
#[path = "../../search/tests/made_up/mod.rs"]
mod made_up;
#[allow(dead_code, reason = "the tests of creates need more of it")]
mod patient;
#[allow(dead_code, reason = "the tests of the search need more of it")]
mod shop;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use abeds_db::supplier_access::{self, ClientRule};
use abeds_search::access::AccessRules;
use counter::{Server, TURN, clean_changes as clean, run};
use jiff::Timestamp;
use laravel::{Application, Result, db};
use patient::{KEY, Patient, create, order, token};
use serde_json::{Value, json};

async fn ask(server: &Server, method: &str, target: &str, body: Value) -> (u16, Value) {
    ask_as(KEY, "", server, method, target, body).await
}

/// Asks with this key in a session, or in none.
async fn ask_as(key: &str, session: &str, server: &Server, method: &str, target: &str, body: Value) -> (u16, Value) {
    let body = if body.is_null() {
        String::new()
    } else {
        body.to_string()
    };
    let target = format!("/client/v1/bookings/{target}");
    let (status, _, answer) = server.ask_in(session, method, &target, key, body).await;
    (status, serde_json::from_str(&answer).unwrap())
}

/// From now on the key may only buy from another supplier.
async fn forbid(server: &Server, key: &str) -> Result<()> {
    let mut rules = supplier_access::load().await?;
    rules.clients.retain(|rule| rule.api_key != key);
    rules.clients.push(ClientRule {
        api_key: key.to_owned(),
        supplier_codes: vec!["juniper".to_owned()],
    });
    let access = Some(Arc::new(AccessRules::new(&rules)));
    server.shop.service.change(|setup| setup.access = access.clone());
    Ok(())
}

/// The itinerary of a new booking. The supplier answers for it at once.
async fn booked(server: &Server, supplier: &Patient) -> String {
    supplier.may_answer.add_permits(1);
    let (status, _, answer) = create(server, &order(&token(server).await, "")).await;
    assert_eq!(status, 201, "{answer}");
    supplier.was_asked.notified().await;
    answer["itinerary_id"].as_str().unwrap().to_owned()
}

async fn change(server: &Server, itinerary_id: &str, token: &str) -> (u16, Value) {
    let target = format!("{itinerary_id}/changes");
    ask(server, "POST", &target, json!({"prebook_token": token})).await
}

/// The statuses of the bookings of the key, the oldest first.
async fn statuses() -> Result<String> {
    let statuses = db::query!(
        "SELECT string_agg(status, ' ' ORDER BY created_at) FROM own_portal.bookings WHERE client_id = {KEY}"
    );
    Ok(statuses.scalar().await?.unwrap_or_default())
}

#[laravel::test(app = made_up::app)]
async fn a_booking_that_is_being_changed_is_not_changed_again(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    clean().await?;
    let supplier = Patient::default().sells(&server).await?;
    let old = booked(&server, &supplier).await;
    let (first, second) = (token(&server).await, token(&server).await);

    let meanwhile = async {
        supplier.was_asked.notified().await;
        let answers = [
            change(&server, &old, &second).await,
            change(&server, &old, &first).await,
        ];
        supplier.may_answer.add_permits(9);
        answers
    };
    let (changed, refused) = tokio::join!(change(&server, &old, &first), meanwhile);

    assert_eq!(
        (changed.0, &changed.1["status"]),
        (200, &json!("completed")),
        "{}",
        changed.1
    );
    for (status, answer) in refused {
        assert_eq!(status, 409, "{answer}");
    }
    assert_eq!(statuses().await?, "CANCELLED CONFIRMED");
    assert_eq!(supplier.creates.load(Ordering::Relaxed), 2);
    assert_eq!(supplier.cancels.load(Ordering::Relaxed), 1);
    clean().await
}

#[laravel::test(app = made_up::app)]
async fn a_stay_that_is_not_sold_any_more_has_no_preview(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    clean().await?;
    let supplier = Patient::default().sells(&server).await?;
    let old = booked(&server, &supplier).await;
    let new = json!({"prebook_token": token(&server).await});
    let target = format!("{old}/changes/preview");
    assert_eq!(ask(&server, "POST", &target, new.clone()).await.0, 200);

    forbid(&server, KEY).await?;

    let (status, answer) = ask(&server, "POST", &target, new).await;
    assert_eq!(status, 404, "{answer}");
    clean().await
}

/// Whichever comes first, the old stay is given back once, and there is never a second new one.
#[laravel::test(app = made_up::app)]
async fn changes_and_a_cancellation_at_the_same_moment(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    for _ in 0..20 {
        clean().await?;
        let supplier = Patient::default().sells(&server).await?;
        let old = booked(&server, &supplier).await;
        let (one, other) = (token(&server).await, token(&server).await);
        supplier.may_answer.add_permits(99);

        let (a, b, c) = tokio::join!(
            change(&server, &old, &one),
            change(&server, &old, &other),
            ask(&server, "DELETE", &old, Value::Null)
        );

        let changes = [&a, &b].into_iter().filter(|(status, _)| *status == 200).count();
        let answers = [a, b, c];
        assert!(
            answers.iter().all(|(status, _)| [200, 409].contains(status)),
            "{answers:?}"
        );
        assert!(changes <= 1, "{answers:?}");
        let left = ["CANCELLED", "CANCELLED CONFIRMED"][changes];
        assert_eq!(statuses().await?, left, "{answers:?}");
        assert_eq!(supplier.creates.load(Ordering::Relaxed), 1 + changes);
        assert_eq!(supplier.cancels.load(Ordering::Relaxed), 1, "{answers:?}");
    }
    clean().await
}

#[laravel::test(app = made_up::app)]
async fn a_client_that_hangs_up_has_changed(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    clean().await?;
    let supplier = Patient::default().sells(&server).await?;
    let old = booked(&server, &supplier).await;
    let new = token(&server).await;

    tokio::select! {
        answer = change(&server, &old, &new) => panic!("the supplier has not answered yet: {answer:?}"),
        () = supplier.was_asked.notified() => {}
    }
    supplier.may_answer.add_permits(9);
    let mut tries = 0;
    loop {
        let (_, answer) = ask(&server, "GET", &format!("{old}/changes"), Value::Null).await;
        if answer["changes"][0]["status"] == "completed" {
            break;
        }
        assert!(tries < 1000, "nobody finished the change: {answer}");
        tries += 1;
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    assert_eq!(statuses().await?, "CANCELLED CONFIRMED");
    assert_eq!(supplier.cancels.load(Ordering::Relaxed), 1);
    clean().await
}

#[laravel::test(app = made_up::app)]
async fn a_client_that_hangs_up_has_renamed_the_guest(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    clean().await?;
    let supplier = Patient::default().sells(&server).await?;
    let itinerary_id = booked(&server, &supplier).await;
    let target = format!("{itinerary_id}/change-requests");
    let wish = json!({"type": "guest_name", "guest": {"first_name": "Ayşe", "last_name": "Kaya"}});

    tokio::select! {
        answer = ask(&server, "POST", &target, wish) => panic!("the supplier has not answered yet: {answer:?}"),
        () = supplier.was_asked.notified() => {}
    }
    supplier.may_answer.add_permits(1);
    let mut tries = 0;
    loop {
        let (_, answer) = ask(&server, "GET", &target, Value::Null).await;
        if answer["change_requests"][0]["status"] == "finalized" {
            break;
        }
        assert!(tries < 1000, "nobody finished the change request: {answer}");
        tries += 1;
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    let (_, booking) = ask(&server, "GET", &itinerary_id, Value::Null).await;
    assert_eq!(booking["guest"]["first_name"], "Ayşe", "{booking}");
    assert_eq!(supplier.details.lock().unwrap().len(), 1);
    clean().await
}

fn app_without_mail() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", made_up::database())
        .with_config(|config, _| config.mail.default = "log".to_owned())
        .create()
}

/// Nobody works on such a request unless an operator sees that no e-mail has left.
#[laravel::test(app = app_without_mail)]
async fn a_request_nobody_is_written_about_says_so(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let unknown = "no recipient: the supplier profile has no change_request_email and CHANGE_REQUEST_EMAIL is not set";
    let unsent = "mail is not configured on this deployment (MAILGUN_API_KEY); logged only";
    for (operations, status, why) in [
        (vec![], "failed", unknown),
        (vec!["ops@abeds.example".to_owned()], "skipped", unsent),
    ] {
        let server = Server::open_with(&app, made_up::clock, |bookings| bookings.operations_mail = operations).await?;
        clean().await?;
        let supplier = Patient::default().sells(&server).await?;
        let itinerary_id = booked(&server, &supplier).await;
        let wish = json!({"type": "other", "message": "A cot, please"});

        let (code, answer) = ask(&server, "POST", &format!("{itinerary_id}/change-requests"), wish).await;

        assert_eq!((code, &answer["status"]), (202, &json!("in_progress")), "{answer}");
        let mut tries = 0;
        let stored = loop {
            let stored = db::query!("SELECT email_status, email_error FROM own_portal.booking_change_requests");
            let stored: Option<(Option<String>, Option<String>)> = stored.select_one_as().await?;
            let stored = stored.unwrap();
            if stored.0.as_deref().is_some_and(|status| status != "pending") {
                break stored;
            }
            assert!(tries < 1000, "it is not stored what became of the e-mail");
            tries += 1;
            tokio::time::sleep(Duration::from_millis(2)).await;
        };
        assert_eq!(stored, (Some(status.to_owned()), Some(why.to_owned())));
    }
    clean().await
}

/// The kind of a session that a client goes on with, once its newest step is over.
async fn kind_of(server: &Server, session: &str, steps: i64) -> Result<String> {
    Ok(server.shop.ended_after(session, steps).await?.0.kind)
}

/// A session is listed as what was done in it last, also when that was refused or failed.
#[laravel::test(app = made_up::app)]
async fn a_session_of_a_search_becomes_one_of_a_change(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open_with(&app, made_up::clock, |bookings| bookings.guards_changes = true).await?;
    clean().await?;
    let supplier = Patient::default().sells(&server).await?;
    let old = booked(&server, &supplier).await;
    let new_session = async || {
        let place = json!({"region_id": "178043", "checkin": "2027-06-01", "checkout": "2027-06-03", "limit": 1});
        let answer = server
            .send("/client/v1/search/by-location", KEY, place.to_string())
            .await;
        // What comes next counts its step from what the log has by then.
        let kind = kind_of(&server, &answer.1, 1).await?;
        assert_eq!(kind, "shopping");
        Ok::<_, laravel::Error>(answer.1)
    };
    let (new, target) = (token(&server).await, format!("{old}/changes"));
    let change = json!({"prebook_token": new});

    let session = new_session().await?;
    let wish = json!({"type": "other", "message": "A cot, please"});
    let requests = format!("{old}/change-requests");
    let (status, answer) = ask_as(KEY, &session, &server, "POST", &requests, wish).await;
    assert_eq!(status, 202, "{answer}");
    assert_eq!(kind_of(&server, &session, 2).await?, "update");

    let session = new_session().await?;
    run("UPDATE own_portal.bookings SET total_amount = 1 WHERE client_id = 'key-free'").await?;
    let (status, answer) = ask_as(KEY, &session, &server, "POST", &target, change.clone()).await;
    assert_eq!(status, 422, "{answer}");
    assert_eq!(kind_of(&server, &session, 2).await?, "change");

    let session = new_session().await?;
    run("UPDATE own_portal.bookings SET total_amount = 100000 WHERE client_id = 'key-free'").await?;
    // It asks for more once it is booked.
    let dearer = Patient {
        price_at_booking: 1e6,
        ..Default::default()
    };
    dearer.sells(&server).await?;
    let change = json!({"prebook_token": token(&server).await});
    let (status, answer) = ask_as(KEY, &session, &server, "POST", &target, change).await;
    assert_eq!(
        answer["error"]["details"]["change_status"], "failed",
        "{status} {answer}"
    );
    assert_eq!(kind_of(&server, &session, 2).await?, "change");
    clean().await
}

/// The new stay may be bought where the hotel is cheapest now.
#[laravel::test(app = made_up::app)]
async fn a_hotel_stays_the_same_at_another_supplier(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    clean().await?;
    let supplier = Patient::default().sells(&server).await?;
    let old = booked(&server, &supplier).await;
    let new = json!({"prebook_token": token(&server).await});
    let property = db::query!(
        "SELECT a.property_id FROM own_portal.bookings b
         JOIN own_portal.hotel_members o ON o.property_id = b.property_id
         JOIN own_portal.hotel_members a ON a.hotel_id = o.hotel_id AND a.property_id <> o.property_id
         WHERE b.itinerary_id = {old} LIMIT 1"
    );
    let property: String = property.scalar().await?.expect("the hotel is at two suppliers");
    db::query!("UPDATE own_portal.bookings SET property_id = {property} WHERE itinerary_id = {old}")
        .update()
        .await?;

    let (status, answer) = ask(&server, "POST", &format!("{old}/changes/preview"), new).await;

    assert_eq!(status, 200, "{answer}");
    clean().await
}

#[laravel::test(app = made_up::app)]
async fn a_test_change_takes_over_the_whole_guest(app: Application) -> Result<()> {
    const TESTER: &str = "key-test";
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    clean().await?;
    let place = json!({"region_id": "178043", "checkin": "2027-06-01", "checkout": "2027-06-03", "limit": 20,
                       "occupancies": [{"adults": 2}, {"adults": 2}]});
    let (_, _, found) = server
        .send("/client/v1/search/by-location", TESTER, place.to_string())
        .await;
    let found: Value = serde_json::from_str(&found).unwrap();
    let rates_of = |hotel: &Value| -> Vec<(i64, String, Value)> {
        let rooms = hotel["rooms"].as_array().unwrap().iter();
        let rates = rooms.flat_map(|room| room["rates"].as_array().unwrap());
        let rate = |rate: &Value| {
            // Without it the rate is for all rooms.
            let room = rate["room_indexes"][0].as_i64()?;
            let id = rate["rate_id"].as_str().unwrap();
            let live = server.shop.service.offer(TESTER, id, Timestamp::MIN).unwrap();
            let seller = live.found().offer.property_id.to_owned();
            Some((room, seller, rate["rate_id"].clone()))
        };
        rates.filter_map(rate).collect()
    };
    // Rates of one seller, for the first room and for the second.
    let pair = found["properties"].as_array().unwrap().iter().find_map(|hotel| {
        let rates = rates_of(hotel);
        let (_, seller, second) = rates.iter().find(|(room, ..)| *room == 1)?;
        let (.., first) = rates.iter().find(|(room, by, _)| *room == 0 && by == seller)?;
        Some([first.clone(), second.clone()])
    });
    let pair = pair.expect("a supplier sells room by room");
    let quote = async || {
        let (status, answer) = ask_as(TESTER, "", &server, "POST", "quote", json!({"rate_ids": pair})).await;
        assert_eq!(status, 200, "{answer}");
        answer["prebook_token"].clone()
    };
    let guest = json!({"first_name": "Jane", "last_name": "Doe", "email": "jane@guest.example", "title": "MRS"});
    let order = json!({"prebook_token": quote().await, "guest": guest});
    let (status, _, booked) = server.post("/client/v1/bookings", TESTER, order.to_string()).await;
    assert_eq!(status, 201, "{booked}");
    let booked: Value = serde_json::from_str(&booked).unwrap();
    let old = booked["itinerary_id"].as_str().unwrap();
    let new = json!({"prebook_token": quote().await});

    let target = format!("{old}/changes");
    let (status, changed) = ask_as(TESTER, "", &server, "POST", &target, new.clone()).await;
    assert_eq!(status, 200, "{changed}");
    assert_eq!(changed["new_booking"]["guest"]["title"], "MRS", "{changed}");

    let new = json!({"prebook_token": quote().await});
    forbid(&server, TESTER).await?;
    let target = format!("{}/changes/preview", changed["new_itinerary_id"].as_str().unwrap());
    let (status, answer) = ask_as(TESTER, "", &server, "POST", &target, new).await;
    assert_eq!(status, 404, "{answer}");
    clean().await
}

/// The bookings of the events that wait for the client, the oldest first.
async fn events() -> Result<String> {
    let kinds = db::query!(
        "SELECT string_agg(event_type, ' ' ORDER BY id) FROM own_portal.partner_webhook_deliveries
         WHERE client_id = {KEY}"
    );
    Ok(kinds.scalar().await?.unwrap_or_default())
}

#[laravel::test(app = made_up::app)]
async fn a_booking_that_stays_the_same_is_no_news(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    clean().await?;
    let supplier = Patient::default().sells(&server).await?;
    let old = booked(&server, &supplier).await;
    run(
        "INSERT INTO own_portal.partner_webhook_subscriptions (client_id, url, secret_ciphertext, secret_nonce)
         VALUES ('key-free', 'https://hooks.example.com/', '\\x00', '\\x00')",
    )
    .await?;
    let rename = async |last_name: &str| {
        supplier.may_answer.add_permits(1);
        let wish = json!({"type": "guest_name", "guest": {"first_name": "Jane", "last_name": last_name}});
        let (status, answer) = ask(&server, "POST", &format!("{old}/change-requests"), wish).await;
        assert_eq!(answer["status"], "finalized", "{status} {answer}");
        events().await
    };

    assert_eq!(rename("Doe").await?, "booking.change_request.updated");
    let news = "booking.change_request.updated booking.updated booking.change_request.updated";
    assert_eq!(rename("Kaya").await?, news);
    clean().await
}

/// A line that was cancelled is not at the supplier any more, so there is only one left to ask about.
#[laravel::test(app = made_up::app)]
async fn a_cancelled_line_does_not_stop_an_online_change(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    clean().await?;
    let supplier = Patient::default().sells(&server).await?;
    let old = booked(&server, &supplier).await;
    run("INSERT INTO own_portal.booking_lines
             (booking_id, line_number, supplier_id, supplier_code, supplier_ref_id, status, supplier_reference_context,
              supplier_reference_context_key_version, cost, cost_currency, cost_sar, cost_to_sar_rate, cost_usd,
              cost_to_usd_rate, cost_eur, cost_to_eur_rate)
         SELECT booking_id, 2, supplier_id, supplier_code, 'S-2', 'CANCELLED', supplier_reference_context,
                supplier_reference_context_key_version, cost, cost_currency, cost_sar, cost_to_sar_rate, cost_usd,
                cost_to_usd_rate, cost_eur, cost_to_eur_rate
         FROM own_portal.booking_lines
         WHERE booking_id IN (SELECT booking_id FROM own_portal.bookings WHERE client_id = 'key-free')")
    .await?;
    supplier.may_answer.add_permits(1);
    let wish = json!({"type": "special_request", "special_request": "A high floor"});

    let (status, answer) = ask(&server, "POST", &format!("{old}/change-requests"), wish).await;

    assert_eq!(answer["status"], "finalized", "{status} {answer}");
    clean().await
}

/// An operator who settles a request while the supplier is asked has the last word.
#[laravel::test(app = made_up::app)]
async fn a_request_is_settled_once(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    clean().await?;
    let supplier = Patient::default().sells(&server).await?;
    let old = booked(&server, &supplier).await;
    let target = format!("{old}/change-requests");
    let wish = json!({"type": "guest_name", "guest": {"first_name": "Jane", "last_name": "Kaya"}});

    let meanwhile = async {
        supplier.was_asked.notified().await;
        let settled =
            run("UPDATE own_portal.booking_change_requests SET status = 'rejected', resolved_by = 'operator'");
        settled.await.unwrap();
        supplier.may_answer.add_permits(1);
    };
    let ((status, answer), ()) = tokio::join!(ask(&server, "POST", &target, wish), meanwhile);

    let message = answer["message"].as_str().unwrap();
    assert!(message.contains("operations will confirm it"), "{status} {answer}");
    let (_, requests) = ask(&server, "GET", &target, Value::Null).await;
    assert_eq!(requests["change_requests"][0]["status"], "rejected", "{requests}");
    let (_, booking) = ask(&server, "GET", &old, Value::Null).await;
    assert_eq!(booking["guest"]["last_name"], "Doe", "{booking}");
    clean().await
}
