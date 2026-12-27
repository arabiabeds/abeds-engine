//! What the recordings of the Go service cannot show about bookings of agencies, their changes and their cancellations:
//! two at a time, an agent who closes the page, a server that stops in between, and money that cannot be written. Needs
//! the clone `abeds_catalogue`: see `parity/goldens/catalogue`.

mod desk;
#[path = "../crates/search/tests/made_up/mod.rs"]
mod made_up;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use abeds_retail::RetailService;
use abeds_search::Connections;
use desk::card_provider::CardProvider;
use desk::clean;
use desk::operator::Operator;
use laravel::db;
use laravel::testing::prelude::*;
use made_up::patient::Patient;
use serde_json::{Value, json};

const AGENT: i64 = 9_000_001;
/// There is no such agency, so no row of the ledger can name it.
const NOBODY: i64 = 8_999_999;

static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn on_the_clone() -> Application {
    desk::app_at("2026-12-25T12:00:00Z")
}

/// A root agency with this much credit, whose only supplier is the one that waits.
async fn open(app: &Application, credit: f64) -> laravel::Result<Arc<Patient>> {
    Ok(open_with_cards(app, credit).await?.0)
}

/// The same with a provider that can hold cards. Until one is used it makes no difference.
async fn open_with_cards(app: &Application, credit: f64) -> laravel::Result<(Arc<Patient>, Arc<CardProvider>)> {
    clean().await?;
    desk::run(&format!(
        "INSERT INTO own_portal.retail_agencies (id, organization_id, name, default_currency, status, credit_currency,
             credit_limit, created_by)
         OVERRIDING SYSTEM VALUE VALUES ({AGENT}, 1, 'Made up', 'USD', 'active', 'USD', {credit}, 'test')"
    ))
    .await?;
    desk::run(&format!(
        "INSERT INTO own_portal.retail_agency_closure (ancestor_id, descendant_id, depth) VALUES ({AGENT}, {AGENT}, 0)"
    ))
    .await?;
    desk::run(&format!(
        "INSERT INTO own_portal.retail_users (id, agency_id, email, full_name, password_hash, role, status, created_by)
         OVERRIDING SYSTEM VALUE
         VALUES ({AGENT}, {AGENT}, 'agent@parity.example', 'Jane Doe', 'pbkdf2-sha256$1$AA$AA', 'admin', 'active', 'test')"
    ))
    .await?;
    let search = desk::open(app).await?;
    let mut supplier = Patient::default();
    supplier.offers.rooms = made_up::rooms_by_property().await?;
    let supplier = Arc::new(supplier);
    let mut connections = Connections::default();
    connections.insert_main(1, supplier.clone());
    search.change(|setup| setup.connections = Arc::new(connections));
    let provider = Arc::new(CardProvider::default());
    app.swap(desk::retail(&search)?.with_cards(provider.clone(), "https://agents.example.com"));
    Ok((supplier, provider))
}

async fn post(app: &Application, target: &str, form: Value) -> (u16, Value) {
    let request = desk::request(app, AGENT, "POST", &format!("/retail/v1/{target}")).await;
    let response = request.body(form.to_string()).await;
    (
        response.status().as_u16(),
        serde_json::from_str(&response.text()).unwrap(),
    )
}

/// Searches, and has the first rate confirmed as often as asked. All of them cost the same.
async fn quotes(app: &Application, count: usize) -> Vec<Value> {
    let form = json!({"destination": "Dubai", "checkin": "2027-06-03", "checkout": "2027-06-05"});
    let (_, mut found) = post(app, "searches", form).await;
    while found["complete"] == false {
        let (id, seen) = (found["search_id"].as_str().unwrap(), &found["revision"]);
        let target = format!("/retail/v1/searches/{id}?after={seen}");
        found = desk::request(app, AGENT, "GET", &target).await.await.json();
    }
    let rate = &found["hotels"][0]["rooms"][0]["rates"][0];
    let mut quotes = Vec::new();
    for _ in 0..count {
        let form = json!({"search_id": found["search_id"], "offer_id": rate["offer_id"]});
        let (status, quote) = post(app, "quotes", form).await;
        assert_eq!(status, 200, "{quote}");
        quotes.push(quote);
    }
    quotes
}

async fn book(app: &Application, quote: &Value) -> (u16, Value) {
    let guest = json!({"first_name": "Jane", "last_name": "Doe", "email": "jane@guest.example"});
    post(app, "bookings", json!({"quote_id": quote["quote_id"], "guest": guest})).await
}

/// Opens a payment of one card for a quote. Returns its id and the amount.
async fn open_payment(app: &Application, quote: &Value) -> (String, f64) {
    let guest = json!({"first_name": "Jane", "last_name": "Doe", "email": "jane@guest.example"});
    let form = json!({"quote_id": quote["quote_id"], "guest": guest});
    let (status, payment) = post(app, "payments/sessions", form).await;
    assert_eq!(status, 201, "{payment}");
    (
        payment["session_id"].as_str().unwrap().to_owned(),
        payment["total"].as_f64().unwrap(),
    )
}

/// The same, and the browser has the money held.
async fn pay(app: &Application, provider: &CardProvider, quote: &Value) -> (String, f64) {
    let payment = open_payment(app, quote).await;
    provider.happens(&["confirm".to_owned(), "pi_fake_1".to_owned()]);
    payment
}

/// A booking that the supplier has confirmed: its id and what the agency owes for it.
async fn booked(app: &Application, supplier: &Patient) -> (i64, f64) {
    let quote = quotes(app, 1).await.remove(0);
    supplier.may_answer.add_permits(1);
    let (status, booking) = book(app, &quote).await;
    assert_eq!(status, 201, "{booking}");
    (booking["id"].as_i64().unwrap(), quote["net_total"].as_f64().unwrap())
}

async fn cancel(app: &Application, id: i64) -> (u16, Value) {
    post(app, &format!("bookings/{id}/cancel"), json!({})).await
}

/// Has the refunds of a booking written for another agency. With [`NOBODY`] they cannot be written at all.
async fn move_ledger(id: i64, agency_id: i64) -> laravel::Result<()> {
    db::query!(
        "UPDATE own_portal.retail_bookings SET chain = jsonb_set(chain, '{{0,agency_id}}', to_jsonb({agency_id}::bigint))
         WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(())
}

/// The process that held the booking is long gone.
async fn nobody_is_at_it(id: i64) -> laravel::Result<()> {
    db::query!("UPDATE own_portal.retail_bookings SET updated_at = now() - interval '4 minutes' WHERE id = {id}")
        .update()
        .await?;
    Ok(())
}

/// What an operator does who has an agency refunded again.
async fn settle_again(app: &Application, id: i64) -> laravel::Result<&'static str> {
    let itinerary_id = db::query!("SELECT itinerary_id FROM own_portal.retail_bookings WHERE id = {id}");
    let itinerary_id = itinerary_id.scalar::<String>().await?.unwrap();
    let retail = app.resolve::<RetailService>().await.into();
    let settlement = RetailService::retry_settlement(&retail, &itinerary_id, "test").await?;
    Ok(settlement.as_str())
}

/// Waits for what goes on after the page was closed.
async fn becomes(status: &str) -> laravel::Result<()> {
    for _ in 0..1000 {
        if state().await?.0 == [status] {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    panic!("the booking does not become {status}")
}

/// The status of every booking of the agency, and what it owes.
async fn state() -> laravel::Result<(Vec<String>, f64)> {
    let statuses = db::query!("SELECT status FROM own_portal.retail_bookings WHERE agency_id = {AGENT} ORDER BY id");
    let statuses: Vec<(String,)> = statuses.select_as().await?;
    let owed =
        db::query!("SELECT coalesce(sum(amount), 0)::float8 FROM own_portal.retail_ledger WHERE agency_id = {AGENT}");
    let owed = owed.scalar::<f64>().await?.unwrap();
    Ok((statuses.into_iter().map(|(status,)| status).collect(), owed))
}

#[laravel::test(app = on_the_clone)]
async fn an_agent_who_closes_the_page_has_booked(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let supplier = open(&app, 1_000_000.0).await?;
    let quote = quotes(&app, 1).await.remove(0);

    tokio::select! {
        answer = book(&app, &quote) => panic!("the supplier has not answered yet: {answer:?}"),
        () = supplier.was_asked.notified() => {}
    }
    // The money is reserved before the supplier knows anything.
    let price = quote["net_total"].as_f64().unwrap();
    assert_eq!(state().await?, (vec!["pending".to_owned()], price));
    supplier.may_answer.add_permits(1);
    becomes("confirmed").await?;

    assert_eq!(state().await?.1, price);
    assert_eq!(book(&app, &quote).await.0, 404, "a quote is booked once");
    assert_eq!(supplier.creates.load(Ordering::Relaxed), 1);
    clean().await
}

#[laravel::test(app = on_the_clone)]
async fn without_a_mail_provider_the_agency_reads_that_nothing_was_sent(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let supplier = open(&app, 1_000_000.0).await?;
    let (id, _) = booked(&app, &supplier).await;
    supplier.may_answer.add_permits(1);
    assert_eq!(cancel(&app, id).await.0, 200);

    let mut letters = json!([]);
    for _ in 0..1000 {
        let target = format!("/retail/v1/bookings/{id}/notifications");
        let page: Value = desk::request(&app, AGENT, "GET", &target).await.await.json();
        letters = page["notifications"].clone();
        if letters.as_array().unwrap().len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }

    let mut told: Vec<String> = Vec::new();
    for letter in letters.as_array().unwrap() {
        assert_eq!(letter["recipients"], "agent@parity.example");
        assert_eq!(letter.get("error"), None);
        told.push(format!("{} {}", letter["kind"], letter["status"]).replace('"', ""));
    }
    told.sort();
    assert_eq!(told, ["booking_cancelled skipped", "booking_confirmed skipped"]);
    clean().await
}

#[laravel::test(app = on_the_clone)]
async fn two_bookings_do_not_spend_the_same_credit(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let supplier = open(&app, 1_000_000.0).await?;
    let quotes = quotes(&app, 2).await;
    let price = quotes[0]["net_total"].as_f64().unwrap();
    db::query!("UPDATE own_portal.retail_agencies SET credit_limit = {price}::float8 * 1.5 WHERE id = {AGENT}")
        .update()
        .await?;

    supplier.may_answer.add_permits(2);
    let ((one, first), (other, second)) = tokio::join!(book(&app, &quotes[0]), book(&app, &quotes[1]));

    let (mut statuses, refused) = ([one, other], if one == 201 { second } else { first });
    statuses.sort_unstable();
    assert_eq!(statuses, [201, 422]);
    assert_eq!(refused["error"]["details"]["scope"], "own");
    assert_eq!(state().await?, (vec!["confirmed".to_owned()], price));
    assert_eq!(supplier.creates.load(Ordering::Relaxed), 1);
    clean().await
}

#[laravel::test(app = on_the_clone)]
async fn an_agent_who_closes_the_page_has_cancelled(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let supplier = open(&app, 1_000_000.0).await?;
    let (id, price) = booked(&app, &supplier).await;
    // The create has left its own.
    supplier.was_asked.notified().await;

    tokio::select! {
        answer = cancel(&app, id) => panic!("the supplier has not answered yet: {answer:?}"),
        () = supplier.was_asked.notified() => {}
    }
    assert_eq!(state().await?, (vec!["cancelling".to_owned()], price));
    supplier.may_answer.add_permits(1);
    becomes("cancelled").await?;

    assert_eq!(state().await?.1, 0.0);
    assert_eq!(supplier.cancels.load(Ordering::Relaxed), 1);
    clean().await
}

/// The platform's booking is cancelled by then. Without the rest the agency would pay for a stay that is gone.
#[laravel::test(app = on_the_clone)]
async fn an_operator_who_closes_the_page_has_an_agency_refunded(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let supplier = open(&app, 1_000_000.0).await?;
    let (id, price) = booked(&app, &supplier).await;
    supplier.was_asked.notified().await;
    let operator = Operator::sign_in(&app).await?;
    let itinerary = db::query!("SELECT itinerary_id FROM own_portal.retail_bookings WHERE id = {id}");
    let target = format!("/api/v1/bookings/{}", itinerary.scalar::<String>().await?.unwrap());

    tokio::select! {
        answer = operator.send("DELETE", &target, "") => panic!("the supplier has not answered yet: {answer:?}"),
        () = supplier.was_asked.notified() => {}
    }
    assert_eq!(state().await?, (vec!["confirmed".to_owned()], price));
    supplier.may_answer.add_permits(1);
    becomes("cancelled").await?;

    assert_eq!(state().await?.1, 0.0);
    // Who it was is the last thing that is written.
    let by = async || {
        db::query!("SELECT operator FROM own_portal.retail_operator_actions WHERE retail_booking_id = {id}")
            .scalar::<String>()
            .await
    };
    for _ in 0..1000 {
        if by().await?.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    assert_eq!(by().await?, Some(operator.name));
    clean().await
}

#[laravel::test(app = on_the_clone)]
async fn a_booking_is_cancelled_and_refunded_once(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let supplier = open(&app, 1_000_000.0).await?;
    let (id, price) = booked(&app, &supplier).await;

    supplier.may_answer.add_permits(2);
    let ((one, first), (other, second)) = tokio::join!(cancel(&app, id), cancel(&app, id));

    let (mut statuses, cancelled) = ([one, other], if one == 200 { first } else { second });
    statuses.sort_unstable();
    assert_eq!(statuses, [200, 409]);
    assert_eq!(cancelled["status"], "cancelled");
    assert_eq!(cancelled["refund"].as_f64(), Some(price));
    assert_eq!(state().await?, (vec!["cancelled".to_owned()], 0.0));
    assert_eq!(supplier.cancels.load(Ordering::Relaxed), 1);
    clean().await
}

/// The supplier has cancelled by then. Nobody may cancel the booking again, or it would be refunded twice once somebody
/// has corrected it.
#[laravel::test(app = on_the_clone)]
async fn a_refund_that_cannot_be_written_keeps_the_booking_held(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let supplier = open(&app, 1_000_000.0).await?;
    let (id, price) = booked(&app, &supplier).await;
    move_ledger(id, NOBODY).await?;

    supplier.may_answer.add_permits(2);
    let (status, answer) = cancel(&app, id).await;
    assert_eq!(status, 500, "{answer}");
    let message = answer["error"]["message"].as_str().unwrap();
    assert!(message.contains("ArabiaBeds will correct it"), "{message}");
    assert_eq!(cancel(&app, id).await.0, 409);
    assert_eq!(state().await?, (vec!["cancelling".to_owned()], price));
    assert_eq!(supplier.cancels.load(Ordering::Relaxed), 1);
    clean().await
}

/// Two operators have the same agency refunded, after the process that did it was gone.
#[laravel::test(app = on_the_clone)]
async fn a_cancellation_that_broke_off_is_refunded_once(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let supplier = open(&app, 1_000_000.0).await?;
    let (id, price) = booked(&app, &supplier).await;
    let refused = settle_again(&app, id).await.unwrap_err().to_string();
    assert!(refused.contains("nothing was settled"), "{refused}");
    move_ledger(id, NOBODY).await?;
    supplier.may_answer.add_permits(1);
    assert_eq!(cancel(&app, id).await.0, 500);
    move_ledger(id, AGENT).await?;
    assert_eq!(state().await?, (vec!["cancelling".to_owned()], price));
    nobody_is_at_it(id).await?;

    let (one, other) = tokio::join!(settle_again(&app, id), settle_again(&app, id));

    let mut outcomes = [one?, other?];
    outcomes.sort_unstable();
    assert!(matches!(outcomes, ["pending" | "settled", "settled"]), "{outcomes:?}");
    assert_eq!(state().await?, (vec!["cancelled".to_owned()], 0.0));
    assert_eq!(supplier.cancels.load(Ordering::Relaxed), 1);
    let refunds = db::query!("SELECT count(*) FROM own_portal.retail_ledger WHERE agency_id = {AGENT} AND amount < 0");
    assert_eq!(refunds.scalar::<i64>().await?, Some(1));
    clean().await
}

/// The agent closes the page while the supplier books. The money is taken all the same, and only then.
#[laravel::test(app = on_the_clone)]
async fn an_agent_who_closes_the_page_has_paid(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let (supplier, provider) = open_with_cards(&app, 0.0).await?;
    let quote = quotes(&app, 1).await.remove(0);
    let (payment, total) = pay(&app, &provider, &quote).await;
    provider.asked();

    let target = format!("payments/sessions/{payment}/complete");
    tokio::select! {
        answer = post(&app, &target, json!({})) => panic!("the supplier has not answered yet: {answer:?}"),
        () = supplier.was_asked.notified() => {}
    }
    assert_eq!(provider.asked(), Vec::<String>::new());
    assert_eq!(post(&app, &target, json!({})).await.0, 409);
    supplier.may_answer.add_permits(1);
    becomes("confirmed").await?;

    let minor = (total * 100.0).round();
    assert_eq!(
        provider.asked(),
        [format!("capture pi_fake_1 {minor} {payment}-capture-1")]
    );
    clean().await
}

/// A page that is closed asks for this with its last breath, and nobody looks for the holds of a payment that has ended.
#[laravel::test(app = on_the_clone)]
async fn an_agent_who_closes_the_page_has_given_the_card_free(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let (_, provider) = open_with_cards(&app, 0.0).await?;
    let quote = quotes(&app, 1).await.remove(0);
    let (payment, _) = pay(&app, &provider, &quote).await;
    provider.asked();
    provider.waits_at("release");

    let target = format!("payments/sessions/{payment}/abort");
    tokio::select! {
        answer = post(&app, &target, json!({})) => panic!("the provider has not answered yet: {answer:?}"),
        () = provider.was_asked.notified() => {}
    }
    provider.may_answer.notify_one();
    let card = async || {
        let status = db::query!("SELECT status FROM own_portal.retail_payment_parts WHERE session_id = {payment}");
        status.scalar::<String>().await
    };
    for _ in 0..1000 {
        if card().await?.as_deref() == Some("canceled") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }

    assert_eq!(card().await?.as_deref(), Some("canceled"));
    assert_eq!(provider.asked(), [format!("release pi_fake_1 {payment}-release-1")]);
    clean().await
}

/// The payment ends while the provider is still asked to hold the card. Whoever has ended it cannot know of that hold.
#[laravel::test(app = on_the_clone)]
async fn a_card_that_is_held_too_late_is_given_free(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let (_, provider) = open_with_cards(&app, 0.0).await?;
    provider.go_on_as(true, 0);
    let quote = quotes(&app, 1).await.remove(0);
    let (payment, _) = open_payment(&app, &quote).await;
    provider.asked();
    provider.waits_at("hold");

    let target = format!("payments/sessions/{payment}");
    let (hold, abort) = (format!("{target}/parts/1/authorise"), format!("{target}/abort"));
    let ((held, answer), (aborted, _)) = tokio::join!(
        post(&app, &hold, json!({"token": "tok_ok", "name": "Jane Doe"})),
        async {
            provider.was_asked.notified().await;
            let answer = post(&app, &abort, json!({})).await;
            provider.may_answer.notify_one();
            answer
        }
    );

    assert_eq!((held, aborted), (500, 200), "{answer}");
    let mut asked = provider.asked();
    asked.retain(|call| call.starts_with("release"));
    let released = ["pi_fake_1", "pay_fake_2"].map(|id| format!("release {id} {payment}-release-1"));
    assert_eq!(asked, released);
    clean().await
}

/// The cards have their money back by then. Another try of the agent would refund them once more. An operator has the
/// rest written later, once nobody can be at it any more, and then the provider is not asked again.
#[laravel::test(app = on_the_clone)]
async fn a_card_refund_that_cannot_be_written_is_written_later(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let (supplier, provider) = open_with_cards(&app, 0.0).await?;
    let quote = quotes(&app, 1).await.remove(0);
    let (payment, total) = pay(&app, &provider, &quote).await;
    supplier.may_answer.add_permits(3);
    let (status, booking) = post(&app, &format!("payments/sessions/{payment}/complete"), json!({})).await;
    assert_eq!(status, 201, "{booking}");
    let id = booking["id"].as_i64().unwrap();
    provider.asked();
    move_ledger(id, NOBODY).await?;

    let (status, answer) = cancel(&app, id).await;
    assert_eq!(status, 500, "{answer}");
    assert_eq!(cancel(&app, id).await.0, 409);
    assert_eq!(state().await?.0, ["cancelling"]);
    let minor = (total * 100.0).round();
    assert_eq!(provider.asked(), [format!("refund pi_fake_1 {minor} refund-{id}-1")]);

    move_ledger(id, AGENT).await?;
    assert_eq!(settle_again(&app, id).await?, "pending");
    nobody_is_at_it(id).await?;
    assert_eq!(settle_again(&app, id).await?, "settled");
    assert_eq!(settle_again(&app, id).await?, "settled");

    assert_eq!(state().await?, (vec!["cancelled".to_owned()], 0.0));
    assert_eq!(provider.asked(), Vec::<String>::new());
    assert_eq!(supplier.cancels.load(Ordering::Relaxed), 1);
    clean().await
}

/// Without the provider the customer would not get the money back.
#[laravel::test(app = on_the_clone)]
async fn a_booking_on_a_card_is_not_cancelled_without_its_provider(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let supplier = open(&app, 1_000_000.0).await?;
    let (id, price) = booked(&app, &supplier).await;
    db::query!("UPDATE own_portal.retail_bookings SET payment_method = 'card' WHERE id = {id}")
        .update()
        .await?;
    let search = app.resolve::<abeds_booking::BookingService>().await.search.clone();
    app.swap(desk::retail(&search)?);

    let (status, answer) = cancel(&app, id).await;
    assert_eq!(answer["error"]["code"], "not_supported", "{status} {answer}");
    assert_eq!(state().await?, (vec!["confirmed".to_owned()], price));
    assert_eq!(supplier.cancels.load(Ordering::Relaxed), 0);
    clean().await
}

async fn change(app: &Application, id: i64, quote: &Value) -> (u16, Value) {
    let form = json!({"quote_id": quote["quote_id"]});
    post(app, &format!("bookings/{id}/change"), form).await
}

/// Two bookings on credit, of which the second is there in place of the first and has this status.
async fn changed_to(app: &Application, supplier: &Patient, status: &str) -> laravel::Result<(i64, i64)> {
    supplier.may_answer.add_permits(2);
    let mut ids = Vec::new();
    for quote in &quotes(app, 2).await {
        let (status, booking) = book(app, quote).await;
        assert_eq!(status, 201, "{booking}");
        ids.push(booking["id"].as_i64().unwrap());
    }
    let (old, new) = (ids[0], ids[1]);
    db::query!(
        "UPDATE own_portal.retail_bookings
         SET status = {status}, replaces_booking_id = {old}, cancel_replaced_on_confirm = TRUE WHERE id = {new}"
    )
    .update()
    .await?;
    Ok((old, new))
}

/// With only half of a change done, two bookings are paid.
#[laravel::test(app = on_the_clone)]
async fn an_agent_who_closes_the_page_has_changed(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let supplier = open(&app, 1_000_000.0).await?;
    let (id, _) = booked(&app, &supplier).await;
    supplier.was_asked.notified().await;
    let quote = quotes(&app, 1).await.remove(0);

    tokio::select! {
        answer = change(&app, id, &quote) => panic!("the supplier has not answered yet: {answer:?}"),
        () = supplier.was_asked.notified() => {}
    }
    assert_eq!(state().await?.0, ["confirmed", "pending"]);
    supplier.may_answer.add_permits(2);
    let changed = ["cancelled", "confirmed"];
    for _ in 0..1000 {
        if state().await?.0 == changed {
            break;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }

    let price = quote["net_total"].as_f64().unwrap();
    assert_eq!(state().await?, (changed.map(str::to_owned).to_vec(), price));
    assert_eq!(supplier.cancels.load(Ordering::Relaxed), 1);
    clean().await
}

/// The server stopped after the new booking and before the old one was cancelled.
#[laravel::test(app = on_the_clone)]
async fn a_change_that_broke_off_is_ended_once(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let supplier = open(&app, 1_000_000.0).await?;
    let (old, _) = changed_to(&app, &supplier, "confirmed").await?;

    let retail = app.resolve::<RetailService>().await;
    supplier.may_answer.add_permits(2);
    let (one, other) = tokio::join!(retail.end_changes(), retail.end_changes());
    one.and(other)?;

    assert_eq!(state().await?.0, ["cancelled", "confirmed"]);
    assert_eq!(supplier.cancels.load(Ordering::Relaxed), 1);
    let by = db::query!("SELECT cancelled_by FROM own_portal.retail_bookings WHERE id = {old}");
    assert_eq!(by.scalar::<String>().await?.unwrap(), "retail:agent@parity.example");
    clean().await
}

#[laravel::test(app = on_the_clone)]
async fn a_booking_takes_part_in_one_change_at_a_time(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let supplier = open(&app, 1_000_000.0).await?;
    let (old, new) = changed_to(&app, &supplier, "on_request").await?;
    let quote = quotes(&app, 1).await.remove(0);
    supplier.may_answer.add_permits(3);

    for (id, why) in [(old, "is already being changed"), (new, "replaces another one")] {
        let (status, answer) = change(&app, id, &quote).await;
        assert_eq!(status, 409, "{answer}");
        let message = answer["error"]["message"].as_str().unwrap();
        assert!(message.contains(why), "{message}");
    }
    // The new one is not wanted any more, so the old one is free again. The quote is as good as before.
    assert_eq!(cancel(&app, new).await.0, 200);
    let (status, answer) = change(&app, old, &quote).await;
    assert_eq!(status, 201, "{answer}");
    assert_eq!(answer["previous"]["status"], "cancelled", "{answer}");
    app.resolve::<RetailService>().await.end_changes().await?;
    assert_eq!(state().await?.0, ["cancelled", "cancelled", "confirmed"]);
    clean().await
}

/// Nobody reads the answer of the pass, and the guest has two bookings.
#[laravel::test(app = on_the_clone)]
async fn our_operations_learn_of_an_old_booking_that_stays(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let supplier = open(&app, 1_000_000.0).await?;
    let (old, _) = changed_to(&app, &supplier, "confirmed").await?;
    supplier.keeps_all.store(true, Ordering::Relaxed);
    supplier.may_answer.add_permits(1);

    app.resolve::<RetailService>().await.end_changes().await?;

    assert_eq!(state().await?.0, ["confirmed", "confirmed"]);
    let told = db::query!(
        "SELECT i.kind, i.failure_reason FROM own_portal.supplier_booking_incidents i
         JOIN own_portal.retail_bookings ours USING (itinerary_id) WHERE ours.id = {old}"
    );
    let (kind, why): (String, String) = told.select_one_as().await?.unwrap();
    assert_eq!(kind, "change_old_not_cancelled");
    assert!(why.starts_with("an agency changed it to "), "{why}");
    clean().await
}

/// The itinerary of a booking that belongs to the API client of the agency.
async fn a_clients_booking(app: &Application, supplier: &Patient) -> laravel::Result<String> {
    let (id, _) = booked(app, supplier).await;
    supplier.was_asked.notified().await;
    for sql in [
        format!(
            "INSERT INTO own_portal.client_retail_links (client_id, agency_id, credit_source)
             SELECT id, {AGENT}, 'retail_ledger' FROM own_portal.clients WHERE api_key = 'key-free'"
        ),
        format!(
            "UPDATE own_portal.bookings SET client_id = 'key-free', client_reference = NULL
             WHERE client_reference = 'retail-{id}'"
        ),
        format!("UPDATE own_portal.retail_bookings SET status = 'failed', itinerary_id = NULL WHERE id = {id}"),
    ] {
        desk::run(&sql).await?;
    }
    let itinerary = db::query!("SELECT itinerary_id FROM own_portal.bookings WHERE client_id = 'key-free'");
    Ok(itinerary.scalar::<String>().await?.unwrap())
}

async fn clean_with_client() -> laravel::Result<()> {
    clean().await?;
    desk::script(include_str!("../parity/goldens/retail_api/clean.sql")).await
}

/// Otherwise the agency has paid for a stay, and the client for another one of the same guest.
#[laravel::test(app = on_the_clone)]
async fn an_agent_who_closes_the_page_has_changed_a_clients_booking(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    clean_with_client().await?;
    let supplier = open(&app, 1_000_000.0).await?;
    let old = a_clients_booking(&app, &supplier).await?;
    let quote = quotes(&app, 1).await.remove(0);
    let form = json!({"quote_id": quote["quote_id"]});
    let target = format!("api-bookings/{old}/change");

    tokio::select! {
        answer = post(&app, &target, form) => panic!("the supplier has not answered yet: {answer:?}"),
        () = supplier.was_asked.notified() => {}
    }
    supplier.may_answer.add_permits(2);
    let ended = async || {
        db::query!(
            "SELECT b.status, c.status FROM own_portal.bookings b
             JOIN own_portal.booking_changes c ON c.old_itinerary_id = b.itinerary_id WHERE b.itinerary_id = {old}"
        )
        .select_one_as::<(String, String)>()
        .await
    };
    let done = Some(("CANCELLED".to_owned(), "completed".to_owned()));
    for _ in 0..1000 {
        if ended().await? == done {
            break;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }

    assert_eq!(ended().await?, done);
    assert_eq!(state().await?.0, ["failed", "confirmed"]);
    clean_with_client().await
}

/// The client has changed another booking to this one, and the hotel has not answered. Moved once more, the guest would
/// be left with two stays.
#[laravel::test(app = on_the_clone)]
async fn a_booking_the_client_waits_for_is_not_changed(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    clean_with_client().await?;
    let supplier = open(&app, 1_000_000.0).await?;
    let new = a_clients_booking(&app, &supplier).await?;
    db::query!(
        "INSERT INTO own_portal.booking_changes (change_id, client_id, status, old_itinerary_id, new_itinerary_id)
         VALUES ('PARITY-1', 'key-free', 'awaiting_new_confirmation', '10999999999', {new})"
    )
    .insert()
    .await?;
    let quote = quotes(&app, 1).await.remove(0);
    let form = json!({"quote_id": quote["quote_id"]});
    supplier.may_answer.add_permits(2);

    let target = format!("api-bookings/{new}/change");
    let (status, answer) = post(&app, &target, form.clone()).await;
    assert_eq!(status, 409, "{answer}");
    assert_eq!(answer["error"]["details"]["reason"], "change_in_progress", "{answer}");
    assert_eq!(state().await?.0, ["failed"]);

    // The hotel has said yes, and the quote is as good as before.
    db::query!("UPDATE own_portal.booking_changes SET status = 'completed'")
        .update()
        .await?;
    let (status, answer) = post(&app, &target, form).await;
    assert_eq!(status, 201, "{answer}");
    assert_eq!(answer["previous"]["status"], "cancelled", "{answer}");
    clean_with_client().await
}
