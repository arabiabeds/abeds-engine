//! What the recordings of the Go service cannot show about the follow-up: two servers at a time, somebody who
//! settles an attempt during its lookup, and a crowd of changes that wait. Needs the clone `abeds_catalogue`:
//! see `parity/goldens/catalogue`.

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

use abeds_search::Connections;
use counter::{Server, TURN, run};
use laravel::{Application, Result, db};
use patient::Patient;

async fn clean() -> Result<()> {
    let sql = include_str!("../../../parity/goldens/follow_up/clean.sql");
    for sql in sql.split(";\n").filter(|sql| !sql.trim().is_empty()) {
        run(sql).await?;
    }
    Ok(())
}

/// A create that came back without an answer a minute ago, at a supplier that has the booking. Nobody noted
/// when to look it up.
async fn left_open(server: &Server) -> Result<Arc<Patient>> {
    clean().await?;
    run("INSERT INTO own_portal.live_offer_holds
             (organization_id, token_hash, client_id, supplier_id, supplier_code, canonical_hotel_id, property_id,
              room_id, rate_id, checkin_date, checkout_date, occupancy, currency, total_amount, refundable,
              confirmation, supplier_context, context_key_version, expires_at, claimed_at)
         SELECT s.organization_id, '\\x00', 'parity', s.id, s.code, h.hotel_id, h.primary_property_id, 'r0', 'rate',
                '2027-06-01', '2027-06-03', '{\"total\": 2}', 'USD', 100, true, 'instant', '\\x00', 1,
                now() + interval '1 hour', now()
         FROM own_portal.suppliers s, own_portal.hotels h
         WHERE s.code = 'expedia' AND h.primary_property_id IS NOT NULL ORDER BY h.hotel_id LIMIT 1")
    .await?;
    run("INSERT INTO own_portal.bookings
             (booking_id, itinerary_id, client_id, property_id, checkin_date, checkout_date, status, total_amount,
              currency, customer_first_name, customer_last_name, customer_email, supplier_id, supplier_code,
              create_hold_id, supplier_check, create_unknown_at, created_at)
         SELECT 'ABD-BKG-PARITY-ALONE', '10999000004', 'key-free', 'p1', '2027-06-01', '2027-06-03', 'BOOKING', 100,
                'USD', 'Jane', 'Doe', 'jane@guest.example', supplier_id, supplier_code, id, 'confirming',
                now() - interval '1 minute', now() - interval '1 minute'
         FROM own_portal.live_offer_holds WHERE client_id = 'parity'")
    .await?;
    let state = server.sealer.seal(b"booked");
    db::query!(
        "INSERT INTO own_portal.booking_lines
             (booking_id, supplier_id, supplier_code, supplier_ref_id, status, is_active, supplier_reference_context,
              supplier_reference_context_key_version, cost, cost_currency, cost_sar, cost_to_sar_rate, cost_usd,
              cost_to_usd_rate, cost_eur, cost_to_eur_rate)
         SELECT booking_id, supplier_id, supplier_code, 'S-1', status, false, {state}, 1, 80, 'USD', 300, 3.75, 80, 1,
                73.6, 0.92
         FROM own_portal.bookings WHERE booking_id = 'ABD-BKG-PARITY-ALONE'"
    )
    .insert()
    .await?;

    let supplier = Arc::new(Patient::default());
    let mut connections = Connections::default();
    connections.insert_main(1, supplier.clone());
    let connections = Arc::new(connections);
    server
        .shop
        .service
        .change(|setup| setup.connections = connections.clone());
    Ok(supplier)
}

async fn status() -> Result<String> {
    let status = db::query!("SELECT status FROM own_portal.bookings WHERE booking_id = 'ABD-BKG-PARITY-ALONE'");
    Ok(status.scalar().await?.unwrap_or_default())
}

#[laravel::test(app = made_up::app)]
async fn an_attempt_is_looked_up_by_one_server(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    let supplier = left_open(&server).await?;

    let another = async {
        supplier.was_asked.notified().await;
        server.bookings.follow_up_open(None).await?;
        supplier.may_answer.add_permits(9);
        Ok(())
    };
    tokio::try_join!(server.bookings.follow_up_open(None), another)?;

    assert_eq!(supplier.retrieves.load(Ordering::Relaxed), 1);
    assert_eq!(status().await?, "CONFIRMED");
    clean().await
}

#[laravel::test(app = made_up::app)]
async fn what_somebody_settles_during_a_lookup_stays(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    let supplier = left_open(&server).await?;

    let somebody = async {
        supplier.was_asked.notified().await;
        run(
            "UPDATE own_portal.bookings SET status = 'FAILED', failure_reason = 'settled', supplier_check = NULL
             WHERE booking_id = 'ABD-BKG-PARITY-ALONE'",
        )
        .await?;
        supplier.may_answer.add_permits(1);
        Ok(())
    };
    tokio::try_join!(server.bookings.follow_up_open(None), somebody)?;

    assert_eq!(status().await?, "FAILED");
    let reason = db::query!("SELECT failure_reason FROM own_portal.bookings WHERE booking_id = 'ABD-BKG-PARITY-ALONE'");
    assert_eq!(reason.scalar::<String>().await?.as_deref(), Some("settled"));
    let is_spent =
        db::query!("SELECT consumed_at IS NOT NULL FROM own_portal.live_offer_holds WHERE client_id = 'parity'");
    assert_eq!(is_spent.scalar::<bool>().await?, Some(false));
    clean().await
}

/// Hotels can take days. Their changes must not take the places of one that can be settled.
#[laravel::test(app = made_up::app)]
async fn changes_that_wait_do_not_hold_up_the_others(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    clean().await?;
    run("INSERT INTO own_portal.bookings
             (booking_id, itinerary_id, client_id, property_id, checkin_date, checkout_date, status, total_amount,
              customer_first_name, customer_last_name, customer_email)
         SELECT 'ABD-BKG-PARITY-' || n, 10999100000 + n, 'key-free', 'p1', '2027-06-01', '2027-06-03',
                CASE WHEN n = 200 THEN 'FAILED' ELSE 'PENDING' END, 100, 'Jane', 'Doe', 'jane@guest.example'
         FROM generate_series(1, 200) n")
    .await?;
    run("INSERT INTO own_portal.booking_changes
             (change_id, client_id, status, old_itinerary_id, new_itinerary_id, created_at)
         SELECT 'PARITY-' || n, 'key-free', 'awaiting_new_confirmation', n, 10999100000 + n,
                now() - make_interval(hours => 300 - n)
         FROM generate_series(1, 200) n")
    .await?;

    server.bookings.settle_changes().await?;

    let settled = db::query!(
        "SELECT string_agg(change_id || ' ' || status, ',') FROM own_portal.booking_changes
         WHERE change_id LIKE 'PARITY-%' AND status <> 'awaiting_new_confirmation'"
    );
    assert_eq!(settled.scalar::<String>().await?.as_deref(), Some("PARITY-200 failed"));
    clean().await
}
