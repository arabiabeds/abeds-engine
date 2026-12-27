//! What the recordings of the Go service cannot show about creates: two at a time, a client that hangs up,
//! an answer that cannot be stored, and what changes between a quote and its booking. Needs the clone
//! `abeds_catalogue`: see `parity/goldens/catalogue`.

#[allow(dead_code, reason = "the other tests of bookings need more of it")]
mod counter;
#[allow(dead_code, reason = "the other tests of bookings need more of it")]
#[path = "../../search/tests/golden/mod.rs"]
mod golden;
#[path = "../../search/tests/made_up/mod.rs"]
mod made_up;
#[allow(dead_code, reason = "the tests of changes need more of it")]
mod patient;
#[allow(dead_code, reason = "the tests of the search need more of it")]
mod shop;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use abeds_booking::{BookingService, Buyer, CreateRequest};
use abeds_db::supplier_access::{self, ClientRule};
use abeds_search::Connections;
use abeds_search::access::AccessRules;
use abeds_supplier::Price;
use axum::http::HeaderMap;
use counter::{Server, TURN, clean, header};
use laravel::mail::{self, Message};
use laravel::{Application, Result, db};
use patient::{KEY, Patient, create, order, token};
use serde_json::{Value, json};
use tokio::sync::oneshot;

async fn count(sql: &'static str) -> Result<i64> {
    Ok(db::default_connection()?.query(sql).scalar().await?.unwrap())
}

#[laravel::test(app = made_up::app)]
async fn a_repeated_create_books_nothing_while_the_first_is_under_way(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    clean().await?;
    let supplier = Patient::default().sells(&server).await?;
    let first = order(&token(&server).await, "one");
    let same_reference = order(&token(&server).await, "one");

    let repeated = async {
        supplier.was_asked.notified().await;
        let answers = (create(&server, &first).await, create(&server, &same_reference).await);
        supplier.may_answer.add_permits(9);
        answers
    };
    let (booked, (same, other)) = tokio::join!(create(&server, &first), repeated);

    assert_eq!(booked.0, 201);
    for (status, headers, _) in [same, other] {
        assert_eq!((status, header(&headers, "retry-after").as_str()), (409, "5"));
    }
    for order in [&first, &same_reference] {
        let (status, headers, body) = create(&server, order).await;
        assert_eq!((status, header(&headers, "idempotent-replay").as_str()), (201, "true"));
        assert_eq!(body["itinerary_id"], booked.2["itinerary_id"]);
    }
    assert_eq!(supplier.creates.load(Ordering::Relaxed), 1);
    clean().await
}

#[laravel::test(app = made_up::app)]
async fn creates_at_the_same_moment_book_once(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    clean().await?;
    let supplier = Patient::default().sells(&server).await?;
    supplier.may_answer.add_permits(99);

    for round in 0..20 {
        let reference = format!("round {round}");
        let (one, other) = (token(&server).await, token(&server).await);
        // Two of them have the token in common, and all the reference.
        let orders = [&one, &one, &other].map(|token| order(token, &reference));
        let (a, b, c) = tokio::join!(
            create(&server, &orders[0]),
            create(&server, &orders[1]),
            create(&server, &orders[2])
        );
        let answers = [a, b, c];
        let is_new = |(status, headers, _): &&(u16, HeaderMap, Value)| {
            *status == 201 && header(headers, "idempotent-replay").is_empty()
        };
        assert_eq!(answers.iter().filter(is_new).count(), 1, "{answers:?}");
        assert!(
            answers.iter().all(|answer| [201, 409].contains(&answer.0)),
            "{answers:?}"
        );
    }
    assert_eq!(supplier.creates.load(Ordering::Relaxed), 20);
    clean().await
}

#[laravel::test(app = made_up::app)]
async fn a_client_that_hangs_up_has_booked(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    clean().await?;
    let supplier = Patient::default().sells(&server).await?;
    let order = order(&token(&server).await, "one");

    tokio::select! {
        answer = create(&server, &order) => panic!("the supplier has not answered yet: {answer:?}"),
        () = supplier.was_asked.notified() => {}
    }
    supplier.may_answer.add_permits(1);
    let mut tries = 0;
    let (_, headers, booked) = loop {
        let answer = create(&server, &order).await;
        if answer.0 == 201 {
            break answer;
        }
        assert_eq!(answer.0, 409);
        assert!(tries < 1000, "nobody finished the booking");
        tries += 1;
        tokio::time::sleep(Duration::from_millis(2)).await;
    };
    assert_eq!(header(&headers, "idempotent-replay"), "true");
    assert_eq!(booked["status"], "CONFIRMED");
    assert_eq!(supplier.creates.load(Ordering::Relaxed), 1);
    clean().await
}

/// The hotel's own number does not fit its column. The client is told that it has no booking, and our
/// operations are told that the supplier has one.
#[laravel::test(app = made_up::app)]
async fn a_booking_that_cannot_be_stored_becomes_an_incident(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    let supplier = Patient {
        hotel_confirmation_number: Some("9".repeat(300)),
        ..Default::default()
    };
    clean().await?;
    let supplier = supplier.sells(&server).await?;
    supplier.may_answer.add_permits(1);

    let (status, _, _) = create(&server, &order(&token(&server).await, "one")).await;

    assert_eq!(status, 500);
    let stored = db::query!(
        "SELECT b.status, i.kind, i.supplier_ref_id, b.failure_reason
         FROM own_portal.bookings b JOIN own_portal.supplier_booking_incidents i USING (booking_id)
         WHERE b.client_id = {KEY}"
    );
    let stored: Option<(String, String, String, String)> = stored.select_one_as().await?;
    let expected = [
        "FAILED",
        "exists_at_supplier",
        "S-1",
        "the supplier booked S-1 but recording the booking failed",
    ];
    assert_eq!(stored, Some(expected.map(str::to_owned).into()));
    clean().await
}

/// The booking stands at the price of the client, and our operations read of the difference.
#[laravel::test(app = made_up::app)]
async fn a_supplier_that_charges_more_is_no_matter_of_the_client(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let mail = mail::fake();
    let recipients = |bookings: &mut BookingService| {
        bookings.price_dispute_mail = vec!["ops@abeds.example".to_owned(), "OPS@abeds.example ".to_owned()];
    };
    let server = Server::open_with(&app, made_up::clock, recipients).await?;
    clean().await?;
    let supplier = Patient {
        price_booked: Some(Price {
            amount: 99_999.5,
            currency: "USD".to_owned(),
        }),
        ..Default::default()
    };
    supplier.sells(&server).await?.may_answer.add_permits(1);

    let (status, _, booked) = create(&server, &order(&token(&server).await, "one")).await;

    assert_eq!(status, 201, "{booked}");
    let dispute: Option<(i64, f64, f64)> = db::query!(
        "SELECT d.id, d.expected_amount::float8, d.booked_amount::float8 FROM own_portal.price_disputes d
         JOIN own_portal.bookings b USING (booking_id) WHERE b.client_id = {KEY}"
    )
    .select_one_as()
    .await?;
    let (_, expected, charged) = dispute.expect("a dispute is open");
    assert_eq!(charged, 99_999.5);
    let letters = async {
        while mail.sent::<Message>().is_empty() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(5), letters)
        .await
        .expect("nobody hears of it");
    let itinerary_id = booked["itinerary_id"].as_str().unwrap();
    let difference = charged - expected;
    mail.assert_sent_times::<Message>(1);
    mail.assert_sent_where::<Message>(|letter| {
        letter.has_to("ops@abeds.example")
            && letter.subject()
                == format!("Price dispute: expedia booking S-1 confirmed {difference:.2} USD above the price")
            && letter.text().is_some_and(|text| {
                text.contains(&format!("Itinerary:        {itinerary_id}\n"))
                    && text.contains(&format!(
                        "Created at:       {expected:.2} USD\nConfirmed at:     99999.50 USD\n"
                    ))
            })
    });
    clean().await
}

#[laravel::test(app = made_up::app)]
async fn what_another_create_sets_aside_is_no_credit(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    clean().await?;
    let supplier = Patient::default().sells(&server).await?;
    let orders = [order(&token(&server).await, "one"), order(&token(&server).await, "two")];
    let price =
        "SELECT ceil(max(total_amount) * 1.5)::int8 FROM own_portal.live_offer_holds WHERE client_id = 'key-free'";
    let limit = count(price).await?;
    db::query!("UPDATE own_portal.clients SET credit_limit_usd = {limit} WHERE api_key = {KEY}")
        .update()
        .await?;

    let second = async {
        supplier.was_asked.notified().await;
        let answer = create(&server, &orders[1]).await;
        supplier.may_answer.add_permits(9);
        answer
    };
    let (first, second) = tokio::join!(create(&server, &orders[0]), second);

    assert_eq!((first.0, second.0), (201, 422), "{}", second.2);
    // Nothing stays set aside, and the hold of the refused create is still good.
    assert_eq!(
        count("SELECT count(*) FROM own_portal.client_credit_reservations").await?,
        0
    );
    db::query!("UPDATE own_portal.clients SET credit_limit_usd = NULL WHERE api_key = {KEY}")
        .update()
        .await?;
    assert_eq!(create(&server, &orders[1]).await.0, 201);
    clean().await
}

#[laravel::test(app = made_up::app)]
async fn nothing_is_booked_that_is_not_sold_any_more(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    clean().await?;
    let supplier = Patient::default().sells(&server).await?;
    supplier.may_answer.add_permits(9);
    let order = order(&token(&server).await, "one");
    let before = server.shop.service.setup();

    // The account is switched off, and the main one does not step in.
    let mut connections = Connections::default();
    connections.insert_main(1, supplier.clone());
    let connections = Arc::new(connections);
    server
        .shop
        .service
        .change(|setup| setup.connections = connections.clone());
    assert_eq!(create(&server, &order).await.0, 500);
    server
        .shop
        .service
        .change(|setup| setup.connections = before.connections.clone());

    // The rules no longer let the client have this supplier.
    let mut rules = supplier_access::load().await?;
    rules.clients.retain(|rule| rule.api_key != KEY);
    rules.clients.push(ClientRule {
        api_key: KEY.to_owned(),
        supplier_codes: vec!["juniper".to_owned()],
    });
    let access = Some(Arc::new(AccessRules::new(&rules)));
    server.shop.service.change(|setup| setup.access = access.clone());
    assert_eq!(create(&server, &order).await.0, 404);
    // Neither do they say what else is wrong with the order.
    let mut wrong = order.clone();
    wrong["rooms"] = json!([{"room_index": 7, "guests": [{"first_name": "Jane", "last_name": "Doe"}]}]);
    assert_eq!(create(&server, &wrong).await.0, 404);
    server.shop.service.change(|setup| setup.access = before.access.clone());

    // Neither has cost the client its hold.
    assert_eq!(supplier.creates.load(Ordering::Relaxed), 0);
    assert_eq!(create(&server, &order).await.0, 201);
    clean().await
}

/// The second create is stopped after it has looked for its reference, and the first one books meanwhile.
#[laravel::test(app = made_up::app)]
async fn a_create_that_comes_too_late_answers_with_the_first(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    clean().await?;
    let supplier = Patient::default().sells(&server).await?;
    supplier.may_answer.add_permits(9);
    let first = order(&token(&server).await, "one");
    let second = order(&token(&server).await, "one");

    let (is_held, held) = oneshot::channel();
    let (is_done, done) = oneshot::channel();
    let holder = db::transaction(async |tx| {
        let hold = db::query!(
            tx,
            "SELECT id FROM own_portal.live_offer_holds WHERE client_id = {KEY} ORDER BY id DESC LIMIT 1 FOR UPDATE"
        );
        hold.scalar::<i64>().await?;
        is_held.send(()).unwrap();
        done.await.unwrap();
        Ok(())
    });
    let late = async {
        held.await.unwrap();
        create(&server, &second).await
    };
    let first = async {
        let mut tries = 0;
        while count(
            "SELECT count(*) FROM pg_stat_activity
             WHERE datname = current_database() AND wait_event_type = 'Lock' AND query LIKE '%live_offer_holds%'",
        )
        .await?
            == 0
        {
            assert!(tries < 1000, "nobody waits for the hold");
            tries += 1;
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        let booked = create(&server, &first).await;
        is_done.send(()).unwrap();
        Ok::<_, laravel::Error>(booked)
    };
    let (held, late, booked) = tokio::join!(holder, late, first);

    held?;
    let booked = booked?;
    assert_eq!((booked.0, late.0), (201, 201), "{}", late.2);
    assert_eq!(late.2["itinerary_id"], booked.2["itinerary_id"]);
    assert_eq!(supplier.creates.load(Ordering::Relaxed), 1);
    clean().await
}

#[laravel::test(app = made_up::app)]
async fn a_client_can_have_a_margin_of_its_own(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    clean().await?;
    let supplier = Patient::default().sells(&server).await?;
    supplier.may_answer.add_permits(9);
    db::query!(
        "INSERT INTO own_portal.markup_rules (rule_id, scope, target_id, basis, percentage, priority)
         VALUES ('parity-client', 'client', {KEY}, 'sale', 50, 999)"
    )
    .insert()
    .await?;

    let booked = create(&server, &order(&token(&server).await, "one")).await;

    db::query!("DELETE FROM own_portal.markup_rules WHERE rule_id = 'parity-client'")
        .delete()
        .await?;
    assert_eq!(booked.0, 201);
    let share = db::query!(
        "SELECT round(l.cost / b.total_amount, 2)::float8 FROM own_portal.bookings b
         JOIN own_portal.booking_lines l USING (booking_id) WHERE b.client_id = {KEY}"
    );
    assert_eq!(share.scalar::<f64>().await?, Some(0.5));
    clean().await
}

/// A supplier whose last confirmation has nothing to book by must not be told to book.
#[laravel::test(app = made_up::app)]
async fn a_confirmation_without_a_state_is_not_booked(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    let supplier = Patient {
        state: b"",
        ..Default::default()
    };
    clean().await?;
    let supplier = supplier.sells(&server).await?;

    assert_eq!(create(&server, &order(&token(&server).await, "one")).await.0, 422);

    assert_eq!(supplier.creates.load(Ordering::Relaxed), 0);
    let claimed =
        "SELECT count(*) FROM own_portal.live_offer_holds WHERE client_id = 'key-free' AND claimed_at IS NOT NULL";
    assert_eq!(count(claimed).await?, 0);
    clean().await
}

/// An operator books for nobody: no client pays, none is told, and the guest is a test guest.
#[laravel::test(app = made_up::app)]
async fn the_portal_books_for_no_client(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    clean().await?;
    let supplier = Patient::default().sells(&server).await?;
    supplier.may_answer.add_permits(1);
    let order = order(&token(&server).await, "one");
    db::query!("UPDATE own_portal.clients SET credit_limit_usd = 0 WHERE api_key = {KEY}")
        .update()
        .await?;
    let operator = Buyer {
        tenant: KEY.to_owned(),
        client_id: None,
        portal_user: None,
        stand_in: None,
        is_test: false,
        is_agency: false,
        recorder: None,
    };

    let request: CreateRequest = serde_json::from_value(order)?;
    let booked = server.bookings.create(&operator, request).await;

    let booked = booked.expect("the portal needs no credit").booking;
    assert_eq!(
        (booked.guest_first_name.as_str(), booked.guest_last_name.as_str()),
        ("Test", "Test")
    );
    assert_eq!(booked.client_id, None);
    clean().await
}
