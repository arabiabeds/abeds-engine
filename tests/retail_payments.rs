//! Card payments that nobody goes on with, and what comes of a booking that is paid by card after its create. The card
//! provider is a made-up one. Needs the test database: see `parity/test-db`.

#[path = "desk/card_provider.rs"]
#[allow(dead_code)]
mod card_provider;

use std::sync::Arc;

use abeds_booking::BookingService;
use abeds_retail::RetailService;
use abeds_search::SearchService;
use card_provider::CardProvider;
use jiff::Timestamp;
use laravel::db;
use laravel::testing::prelude::*;

const LOOK_AFTER: &str = "look-after-card-payments";
const SETTLE: &str = "settle-open-retail-bookings";
const HOST: &str = "retail.parity.example";

fn switched_on() -> Application {
    app::testing::configure().with_env("BOOKING_RECONCILE", "on").create()
}

fn switched_off() -> Application {
    app::testing::configure().with_env("BOOKING_RECONCILE", "off").create()
}

/// A made-up provider behind the retail site, and an agency with one agent.
async fn open(app: &Application) -> laravel::Result<Arc<CardProvider>> {
    let provider = Arc::new(CardProvider::default());
    let search = app.resolve::<SearchService>().await.into();
    let bookings = app.resolve::<BookingService>().await.into();
    let service = RetailService::new(search, bookings, Timestamp::now);
    app.swap(service.with_cards(provider.clone(), "https://agents.example.com"));

    db::query!(
        "INSERT INTO own_portal.retail_agencies (id, organization_id, name, default_currency, status, credit_currency,
             credit_limit, created_by)
         OVERRIDING SYSTEM VALUE VALUES (1, 1, 'Made up', 'USD', 'active', 'USD', 0, 'test')"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO own_portal.retail_users (id, agency_id, email, full_name, password_hash, role, status, created_by)
         OVERRIDING SYSTEM VALUE VALUES (1, 1, 'agent@parity.example', 'Jane Doe', 'pbkdf2-sha256$1$AA$AA', 'admin', 'active', 'test')"
    )
    .insert()
    .await?;
    Ok(provider)
}

/// A payment of 100 with one card, called like the payment, that was last touched so many minutes ago.
async fn write_payment(provider: &CardProvider, id: &str, status: &str, minutes: i32) -> laravel::Result<()> {
    provider.holds(id, 10_000);
    db::query!(
        "INSERT INTO own_portal.retail_payment_sessions (id, agency_id, user_id, quote_id, gateway, status, currency,
             total, created_at, updated_at)
         VALUES ({id}, 1, 1, 'rq_1', 'fake', {status}, 'USD', 100, now() - make_interval(mins => {minutes}),
             now() - make_interval(mins => {minutes}))"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO own_portal.retail_payment_parts (session_id, seq, gateway_ref, amount, currency, status)
         VALUES ({id}, 1, {id}, 100, 'USD', 'requires_capture')"
    )
    .insert()
    .await?;
    Ok(())
}

/// A booking for 100 that the payment pays, and what the platform has of it.
async fn write_booking(id: i64, payment_id: &str, status: &str, platform_status: &str) -> laravel::Result<()> {
    let itinerary_id = format!("I-{id}");
    db::query!(
        r#"INSERT INTO own_portal.retail_bookings (id, itinerary_id, agency_id, user_id, status, property_id, hotel_name,
             checkin, checkout, nights, adults, guest_first_name, guest_last_name, guest_email, currency, net_total,
             sale_total, chain, supplier_total, supplier_currency, refundability, payment_method, payment_session_id,
             card_amount)
         OVERRIDING SYSTEM VALUE
         VALUES ({id}, {itinerary_id}, 1, 1, {status}, 'made-up', 'Made up', '2027-06-01', '2027-06-03', 2, 2, 'Jane',
             'Doe', '', 'USD', 100, 110,
             '[{{"agency_id": 1, "net_total": 100, "credit_currency": "USD", "credit_amount": 100, "card_credit": 100}}]',
             90, 'USD', 'refundable', 'card', {payment_id}, 100)"#
    )
    .insert()
    .await?;
    for (kind, amount) in [("booking", 100), ("card_payment", -100)] {
        db::query!(
            "INSERT INTO own_portal.retail_ledger (agency_id, booking_id, kind, amount, currency, created_by)
             VALUES (1, {id}, {kind}, {amount}, 'USD', 'test')"
        )
        .insert()
        .await?;
    }
    db::query!(
        "INSERT INTO own_portal.bookings (booking_id, itinerary_id, client_id, client_reference, property_id,
             checkin_date, checkout_date, status, total_amount, customer_first_name, customer_last_name, customer_email)
         VALUES ('B-' || {itinerary_id}::text, {itinerary_id}, 'retail:agency:1', 'retail-' || {id}::bigint, 'made-up',
             '2027-06-01', '2027-06-03', {platform_status}, 90, 'Jane', 'Doe', '')"
    )
    .insert()
    .await?;
    Ok(())
}

/// The status of a payment and of its card, and why it failed.
async fn payment(id: &str) -> laravel::Result<(String, String, Option<String>)> {
    let state = db::query!(
        "SELECT s.status, p.status, s.error FROM own_portal.retail_payment_sessions s
         JOIN own_portal.retail_payment_parts p ON p.session_id = s.id WHERE s.id = {id}"
    );
    Ok(state.select_one_as().await?.unwrap())
}

async fn booking(id: i64) -> laravel::Result<String> {
    let status = db::query!("SELECT status FROM own_portal.retail_bookings WHERE id = {id}");
    Ok(status.scalar::<String>().await?.unwrap())
}

fn is(status: &str, card: &str, error: Option<&str>) -> (String, String, Option<String>) {
    (status.to_owned(), card.to_owned(), error.map(str::to_owned))
}

#[laravel::test(app = switched_on)]
async fn cards_are_given_free_when_nobody_goes_on(app: Application) -> laravel::Result<()> {
    let provider = open(&app).await?;
    write_payment(&provider, "old", "open", 31).await?;
    write_payment(&provider, "new", "open", 29).await?;

    app.tick(LOOK_AFTER).await?;

    let reason = Some("abandoned: never completed");
    assert_eq!(payment("old").await?, is("aborted", "canceled", reason));
    assert_eq!(payment("new").await?, is("open", "requires_capture", None));
    assert_eq!(provider.asked(), ["release old old-release-1"]);
    Ok(())
}

/// The server stopped after the payment was claimed, and somewhere before its money was taken.
#[laravel::test(app = switched_on)]
async fn a_payment_that_a_crash_left_behind_is_ended(app: Application) -> laravel::Result<()> {
    let provider = open(&app).await?;
    for id in ["unbooked", "failed", "confirmed", "pending", "cancelled"] {
        write_payment(&provider, id, "completing", 11).await?;
    }
    write_payment(&provider, "busy", "completing", 9).await?;
    for (id, status) in [(1, "failed"), (2, "confirmed"), (3, "pending"), (4, "cancelled")] {
        write_booking(id, status, status, "BOOKING").await?;
    }

    for _ in 0..2 {
        app.tick(LOOK_AFTER).await?;
        let reason = Some("the booking was not made");
        assert_eq!(payment("unbooked").await?, is("failed", "canceled", reason));
        assert_eq!(payment("failed").await?, is("failed", "canceled", reason));
        assert_eq!(payment("confirmed").await?, is("completed", "succeeded", None));
        for id in ["pending", "cancelled", "busy"] {
            assert_eq!(payment(id).await?, is("completing", "requires_capture", None), "{id}");
        }
    }

    let mut asked = provider.asked();
    asked.sort();
    let expected = [
        "capture confirmed 10000 confirmed-capture-1",
        "release failed failed-release-1",
        "release unbooked unbooked-release-1",
    ];
    assert_eq!(asked, expected);
    Ok(())
}

#[laravel::test(app = switched_on)]
async fn a_capture_is_ended_when_the_provider_has_decided(app: Application) -> laravel::Result<()> {
    let provider = open(&app).await?;
    provider.happens(&["pending".to_owned(), "yes".to_owned()]);
    for (id, name) in [(1, "taken"), (2, "refused"), (3, "waiting")] {
        write_payment(&provider, name, "completing", 11).await?;
        write_booking(id, name, "confirmed", "CONFIRMED").await?;
    }
    app.tick(LOOK_AFTER).await?;
    assert_eq!(payment("taken").await?, is("completing", "processing", None));

    for (name, takes) in [("taken", "yes"), ("refused", "no")] {
        provider.happens(&["finish".to_owned(), name.to_owned(), takes.to_owned()]);
    }
    app.tick(LOOK_AFTER).await?;

    assert_eq!(payment("taken").await?, is("completed", "succeeded", None));
    assert_eq!(
        payment("refused").await?,
        is("capture_failed", "requires_capture", None)
    );
    assert_eq!(payment("waiting").await?, is("completing", "processing", None));
    // The supplier has accepted, whatever became of the money.
    assert_eq!(booking(2).await?, "confirmed");
    Ok(())
}

/// While the money is not asked for the booking is still pending. Somebody could cancel a confirmed one, and that would
/// refund a card that is charged only then.
#[laravel::test(app = switched_on)]
async fn cards_are_charged_or_given_free_with_the_outcome(app: Application) -> laravel::Result<()> {
    let provider = open(&app).await?;
    for (id, name, platform) in [
        (1, "made", "CONFIRMED"),
        (2, "refused", "FAILED"),
        (3, "open", "BOOKING"),
    ] {
        write_payment(&provider, name, "completing", 1).await?;
        write_booking(id, name, "pending", platform).await?;
    }

    app.tick(SETTLE).await?;

    assert_eq!(
        (&*booking(1).await?, payment("made").await?),
        ("confirmed", is("completed", "succeeded", None))
    );
    let (status, card, _) = payment("refused").await?;
    assert_eq!([&*booking(2).await?, &status, &card], ["failed", "failed", "canceled"]);
    let (status, card, _) = payment("open").await?;
    assert_eq!(
        [&*booking(3).await?, &status, &card],
        ["pending", "completing", "requires_capture"]
    );
    let owed = db::query!("SELECT sum(amount)::float8 FROM own_portal.retail_ledger WHERE booking_id = 2");
    assert_eq!(owed.scalar::<f64>().await?, Some(0.0));
    let rows = db::query!("SELECT count(*) FROM own_portal.retail_ledger WHERE booking_id = 2");
    assert_eq!(rows.scalar::<i64>().await?, Some(4));
    Ok(())
}

#[laravel::test(app = switched_off)]
async fn another_service_can_look_after_the_payments(app: Application) -> laravel::Result<()> {
    let provider = open(&app).await?;
    write_payment(&provider, "old", "open", 31).await?;

    app.tick(LOOK_AFTER).await?;

    assert_eq!(payment("old").await?, is("open", "requires_capture", None));
    Ok(())
}

fn with_stripe() -> Application {
    app::testing::configure()
        .with_envs([
            ("RETAIL_HOST", HOST),
            ("PAYMENT_GATEWAY", "stripe"),
            ("STRIPE_SECRET_KEY", "sk_test_made_up"),
            ("STRIPE_PUBLISHABLE_KEY", "pk_test_made_up"),
            ("STRIPE_WEBHOOK_SECRET", "whsec_made_up"),
        ])
        .create()
}

fn without_cards() -> Application {
    app::testing::configure().with_env("RETAIL_HOST", HOST).create()
}

async fn notice(app: &Application, signature: &str) -> (u16, String) {
    let url = format!("http://{HOST}/retail/v1/payments/webhook");
    let request = app.post(url).header("content-type", "application/json");
    let body = r#"{"id":"evt_1","type":"payment_intent.succeeded","data":{"object":{"id":"pi_1"}}}"#;
    let response = request.header("stripe-signature", signature).body(body).await;
    (response.status().as_u16(), response.text())
}

/// The provider is not signed in, so its signature is all there is.
#[laravel::test(app = with_stripe)]
async fn a_notice_counts_only_with_its_signature(app: Application) -> laravel::Result<()> {
    let (status, answer) = notice(&app, "t=1,v1=00").await;
    assert_eq!(status, 401, "{answer}");
    assert!(answer.contains("webhook signature does not verify"), "{answer}");
    Ok(())
}

#[laravel::test(app = without_cards)]
async fn without_a_provider_there_are_no_notices(app: Application) -> laravel::Result<()> {
    let (status, answer) = notice(&app, "t=1,v1=00").await;
    assert_eq!(status, 404, "{answer}");
    assert!(answer.contains("no payment gateway is configured"), "{answer}");
    Ok(())
}
