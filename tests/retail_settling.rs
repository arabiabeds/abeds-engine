//! The ticks that end what no request of an agency ends: bookings whose create ended without them, and what the platform
//! has learned since. Needs the test database: see `parity/test-db`.

use std::time::Duration;

use laravel::db;
use laravel::testing::prelude::*;

const TICK: &str = "settle-open-retail-bookings";
const CATCH_UP: &str = "catch-up-retail-bookings";

fn switched_on() -> Application {
    with("on")
}

fn switched_off() -> Application {
    with("off")
}

fn with(switch: &str) -> Application {
    app::testing::configure().with_env("BOOKING_RECONCILE", switch).create()
}

fn with_a_lasting_queue() -> Application {
    app::testing::configure()
        .with_envs([("BOOKING_RECONCILE", "on"), ("QUEUE_CONNECTION", "database")])
        .create()
}

/// The tables of a queue in the database, as the framework makes them. Our schema has none yet.
mod queue {
    laravel::queue::tables!();
}

/// An agency with one agent. Its bookings belong to the tenant `retail:agency:1` at the platform.
async fn write_agency() -> laravel::Result<()> {
    db::query!(
        "INSERT INTO own_portal.retail_agencies (id, organization_id, name, default_currency, status, credit_currency,
             credit_limit, created_by)
         OVERRIDING SYSTEM VALUE VALUES (1, 1, 'Made up', 'USD', 'active', 'USD', 1000, 'test')"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO own_portal.retail_users (id, agency_id, email, full_name, password_hash, role, status, created_by)
         OVERRIDING SYSTEM VALUE VALUES (1, 1, 'agent@parity.example', 'Jane Doe', 'pbkdf2-sha256$1$AA$AA', 'admin', 'active', 'test')"
    )
    .insert()
    .await?;
    Ok(())
}

/// A pending booking for 100 that was written so many minutes ago, with its charge.
async fn write_booking(id: i64, itinerary_id: Option<&str>, payment_method: &str, minutes: i32) -> laravel::Result<()> {
    db::query!(
        r#"INSERT INTO own_portal.retail_bookings (id, itinerary_id, agency_id, user_id, status, property_id, hotel_name,
             checkin, checkout, nights, adults, guest_first_name, guest_last_name, guest_email, currency, net_total,
             sale_total, chain, supplier_total, supplier_currency, refundability, payment_method, created_at)
         OVERRIDING SYSTEM VALUE
         VALUES ({id}, {itinerary_id}, 1, 1, 'pending', 'made-up', 'Made up', '2027-06-01', '2027-06-03', 2, 2, 'Jane',
             'Doe', '', 'USD', 100, 110,
             '[{{"agency_id": 1, "net_total": 100, "credit_currency": "USD", "credit_amount": 100}}]', 90, 'USD',
             'refundable', {payment_method}, now() - make_interval(mins => {minutes}))"#
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO own_portal.retail_ledger (agency_id, booking_id, kind, amount, currency, created_by)
         VALUES (1, {id}, 'booking', 100, 'USD', 'test')"
    )
    .insert()
    .await?;
    Ok(())
}

/// What the platform has under an itinerary, for a client and the client's own reference.
async fn write_create(itinerary_id: &str, client: &str, reference: &str, status: &str) -> laravel::Result<()> {
    db::query!(
        "INSERT INTO own_portal.bookings (booking_id, itinerary_id, client_id, client_reference, property_id,
             checkin_date, checkout_date, status, total_amount, customer_first_name, customer_last_name, customer_email)
         VALUES ('B-' || {itinerary_id}::text, {itinerary_id}, {client}, {reference}, 'made-up', '2027-06-01',
             '2027-06-03', {status}, 90, 'Jane', 'Doe', '')"
    )
    .insert()
    .await?;
    Ok(())
}

/// The status of a booking, its itinerary, why it failed and what the agency still owes for it.
async fn state(id: i64) -> laravel::Result<(String, Option<String>, Option<String>, f64)> {
    let state = db::query!(
        "SELECT status, itinerary_id, error,
                (SELECT sum(amount)::float8 FROM own_portal.retail_ledger WHERE booking_id = {id})
         FROM own_portal.retail_bookings WHERE id = {id}"
    );
    Ok(state.select_one_as().await?.unwrap())
}

#[laravel::test(app = switched_on)]
async fn open_bookings_end_as_their_creates_did(app: Application) -> laravel::Result<()> {
    let (ours, theirs) = ("retail:agency:1", "retail:agency:2");
    write_agency().await?;
    for (id, itinerary_id, client, status) in [
        (1, "I-1", ours, "BOOKING"),
        (2, "I-2", ours, "CONFIRMED"),
        (3, "I-3", ours, "PENDING"),
        (4, "I-4", ours, "FAILED"),
        (5, "I-5", theirs, "CONFIRMED"),
    ] {
        write_booking(id, Some(itinerary_id), "credit", 0).await?;
        write_create(itinerary_id, client, &format!("retail-{id}"), status).await?;
    }
    write_booking(6, Some("I-6"), "credit", 0).await?;
    // A crash came before the create of the first, and after that of the next two.
    write_booking(7, None, "credit", 11).await?;
    write_booking(8, None, "credit", 11).await?;
    write_create("I-8", ours, "retail-8", "CONFIRMED").await?;
    write_booking(9, None, "credit", 11).await?;
    write_create("I-9", ours, "retail-9", "BOOKING").await?;
    // This one may be with its supplier right now.
    write_booking(10, None, "credit", 9).await?;

    let ended = [
        (1, "pending", Some("I-1"), None, 100.0),
        (2, "confirmed", Some("I-2"), None, 100.0),
        (3, "on_request", Some("I-3"), None, 100.0),
        (4, "failed", Some("I-4"), Some("failed"), 0.0),
        (5, "failed", Some("I-5"), Some("missing"), 0.0),
        (6, "failed", Some("I-6"), Some("missing"), 0.0),
        (7, "failed", None, Some("missing"), 0.0),
        (8, "confirmed", Some("I-8"), None, 100.0),
        (9, "pending", Some("I-9"), None, 100.0),
        (10, "pending", None, None, 100.0),
    ];
    // What is given back is given back once.
    for _ in 0..2 {
        app.tick(TICK).await?;
        for (id, status, itinerary_id, reason, owed) in ended {
            let reason = reason.map(|reason| format!("the supplier did not confirm the booking ({reason})"));
            let expected = (status.to_owned(), itinerary_id.map(str::to_owned), reason, owed);
            assert_eq!(state(id).await?, expected, "booking {id}");
        }
    }
    Ok(())
}

/// The change tells of a new booking together with the old one. When the old one is gone already, nobody else would.
#[laravel::test(app = switched_on)]
async fn agencies_learn_of_a_changed_booking_whose_old_one_is_gone(app: Application) -> laravel::Result<()> {
    write_agency().await?;
    for (old, new, status) in [(1, 2, "confirmed"), (3, 4, "cancelled")] {
        write_booking(old, Some(&format!("I-{old}")), "credit", 0).await?;
        db::query!("UPDATE own_portal.retail_bookings SET status = {status} WHERE id = {old}")
            .update()
            .await?;
        let itinerary_id = format!("I-{new}");
        write_booking(new, Some(&itinerary_id), "credit", 0).await?;
        write_create(&itinerary_id, "retail:agency:1", &format!("retail-{new}"), "CONFIRMED").await?;
        db::query!("UPDATE own_portal.retail_bookings SET replaces_booking_id = {old} WHERE id = {new}")
            .update()
            .await?;
    }

    app.tick(TICK).await?;

    let mut told: Vec<(i64, String)> = Vec::new();
    for _ in 0..1000 {
        let letters = db::query!("SELECT booking_id, kind FROM own_portal.retail_notifications ORDER BY id");
        told = letters.select_as().await?;
        if !told.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    assert_eq!(told, [(4, "booking_confirmed".to_owned())]);
    Ok(())
}

/// The two tables and a setting are all it takes to make a letter outlive the process that wants it sent.
#[laravel::test(app = with_a_lasting_queue)]
async fn a_letter_can_wait_in_the_database_for_a_worker(app: Application) -> laravel::Result<()> {
    db::transaction(async |tx| queue::migrate(tx).await).await?;
    write_agency().await?;
    write_booking(1, Some("I-1"), "credit", 0).await?;
    write_create("I-1", "retail:agency:1", "retail-1", "CONFIRMED").await?;
    let waiting = async || db::query!("SELECT count(*) FROM own_portal.jobs").scalar::<i64>().await;
    let told = async || {
        let letters = db::query!("SELECT booking_id, kind FROM own_portal.retail_notifications");
        letters.select_as::<(i64, String)>().await
    };

    app.tick(TICK).await?;
    for _ in 0..1000 {
        if waiting().await? != Some(0) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    assert_eq!((waiting().await?, told().await?), (Some(1), Vec::new()));

    app.command("queue:work --stop-when-empty").await.assert_successful();
    let expected = vec![(1, "booking_confirmed".to_owned())];
    assert_eq!((waiting().await?, told().await?), (Some(0), expected));
    Ok(())
}

/// The money of a card moves with its booking, and this server has no card provider.
#[laravel::test(app = switched_on)]
async fn bookings_on_a_card_are_left_alone(app: Application) -> laravel::Result<()> {
    write_agency().await?;
    write_booking(1, Some("I-1"), "card", 0).await?;
    write_booking(2, None, "card", 11).await?;

    app.tick(TICK).await?;

    assert_eq!(state(1).await?.0, "pending");
    assert_eq!(state(2).await?.0, "pending");
    Ok(())
}

#[laravel::test(app = switched_on)]
async fn bookings_that_wait_do_not_hold_up_the_others(app: Application) -> laravel::Result<()> {
    write_agency().await?;
    for id in 1..=100 {
        let itinerary_id = format!("I-{id}");
        write_booking(id, Some(&itinerary_id), "credit", 0).await?;
        write_create(&itinerary_id, "retail:agency:1", &format!("retail-{id}"), "BOOKING").await?;
    }
    write_booking(101, None, "credit", 11).await?;

    app.tick(TICK).await?;

    assert_eq!(state(100).await?.0, "pending");
    assert_eq!(state(101).await?.0, "failed");
    Ok(())
}

#[laravel::test(app = switched_off)]
async fn another_service_can_be_the_one_that_ends_them(app: Application) -> laravel::Result<()> {
    write_agency().await?;
    write_booking(1, None, "credit", 11).await?;
    write_waiting(2, "CONFIRMED").await?;

    app.tick(TICK).await?;
    app.tick(CATCH_UP).await?;

    assert_eq!(state(1).await?.0, "pending");
    assert_eq!(state(2).await?.0, "on_request");
    Ok(())
}

/// A booking the hotel had not confirmed, whose status at the platform is now this one.
async fn write_waiting(id: i64, status: &str) -> laravel::Result<()> {
    let itinerary_id = format!("I-{id}");
    write_booking(id, Some(&itinerary_id), "credit", 0).await?;
    write_create(&itinerary_id, "retail:agency:1", &format!("retail-{id}"), status).await?;
    db::query!("UPDATE own_portal.retail_bookings SET status = 'on_request' WHERE id = {id}")
        .update()
        .await?;
    Ok(())
}

/// A booking of two rooms for 60 and 40. Nobody knew what became of the first one's cancellation, and `outcome` is what
/// an operator has found out.
async fn write_reviewed(id: i64, outcome: &str) -> laravel::Result<()> {
    write_waiting(id, "CONFIRMED").await?;
    db::query!(
        r#"UPDATE own_portal.retail_bookings SET status = 'cancel_review', rooms = '[
               {{"room_index": 0, "adults": 1, "net_total": 60, "sale_total": 66, "status": "cancel_review",
                "review_requested_at": "2026-12-01T10:00:00Z"}},
               {{"room_index": 1, "adults": 1, "net_total": 40, "sale_total": 44}}]'
           WHERE id = {id}"#
    )
    .update()
    .await?;
    db::query!(
        "INSERT INTO own_portal.booking_lines (booking_id, line_number, supplier_id, supplier_code, status, cost,
             cost_currency, cost_sar, cost_to_sar_rate, cost_usd, cost_to_usd_rate, cost_eur, cost_to_eur_rate)
         SELECT 'B-I-' || {id}::bigint, 1, id, code, 'CONFIRMED', 90, 'USD', 337.5, 3.75, 90, 1, 82.8, 0.92
         FROM own_portal.suppliers ORDER BY id LIMIT 1"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO own_portal.booking_room_cancellations (booking_id, itinerary_id, line_id, room_index, status,
             claim_id, sale_amount, partner_refund, partner_penalty, currency)
         SELECT booking_id, 'I-' || {id}::bigint, id, 0, {outcome}, gen_random_uuid(), 54, 27, 27, 'USD'
         FROM own_portal.booking_lines WHERE booking_id = 'B-I-' || {id}::bigint"
    )
    .insert()
    .await?;
    Ok(())
}

#[laravel::test(app = switched_on)]
async fn agencies_learn_what_the_platform_has_learned(app: Application) -> laravel::Result<()> {
    write_agency().await?;
    write_waiting(1, "CONFIRMED").await?;
    write_waiting(2, "PENDING").await?;
    write_reviewed(3, "cancelled").await?;
    write_reviewed(4, "released").await?;
    write_reviewed(5, "unknown").await?;

    for _ in 0..2 {
        app.tick(CATCH_UP).await?;
        for (id, status, owed) in [
            (1, "confirmed", 100.0),
            (2, "on_request", 100.0),
            // Half of the room comes back.
            (3, "confirmed", 70.0),
            (4, "confirmed", 100.0),
            (5, "cancel_review", 100.0),
        ] {
            let (now, _, _, owes) = state(id).await?;
            assert_eq!((&*now, owes), (status, owed), "booking {id}");
        }
    }
    Ok(())
}
