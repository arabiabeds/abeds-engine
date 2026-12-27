//! What the recordings of the Go service do not show about cancellations: two at a time, a client that
//! hangs up, an outcome that cannot be stored, and bookings whose rows do not fit together. Needs the
//! clone `abeds_catalogue`: see `parity/goldens/catalogue`.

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
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use abeds_db::cancellations;
use abeds_search::Connections;
use abeds_supplier::{
    Booking, BookingRequest, CancelQuote, CancelResult, CancelRoomsError, CreateFailure, Offer, Quote, Reference,
    RevalidationRequest, RoomCancelOutcome, RoomCanceller, RoomsCancelQuote, RoomsCancelResult, SearchRequest,
    Snapshot, Supplier,
};
use async_trait::async_trait;
use counter::{Server, TURN, run};
use laravel::db;
use laravel::{Application, Result};
use serde_json::{Value, json};
use tokio::sync::{Notify, Semaphore, oneshot};

const TARGET: &str = "/client/v1/bookings/10999000003";
/// The account of the only supplier.
const ACCOUNT: i64 = 7;

/// A supplier that cancels once the test lets it, and gives this back.
struct Patient {
    refund: f64,
    was_asked: Notify,
    may_answer: Semaphore,
    cancels: AtomicUsize,
}

impl Patient {
    async fn result(&self) -> CancelResult {
        self.cancels.fetch_add(1, Ordering::Relaxed);
        self.was_asked.notify_one();
        self.may_answer.acquire().await.unwrap().forget();
        CancelResult {
            cancelled: true,
            refund_amount: Some(self.refund),
            penalty_amount: Some(0.0),
            currency: "USD".to_owned(),
        }
    }
}

#[async_trait]
impl Supplier for Patient {
    fn code(&self) -> &str {
        "iol"
    }

    fn max_codes_per_request(&self) -> usize {
        1
    }

    async fn search(&self, _: &SearchRequest<'_>) -> abeds_supplier::Result<Vec<Offer>> {
        unreachable!()
    }

    async fn revalidate(&self, _: &[u8], _: &RevalidationRequest) -> abeds_supplier::Result<Quote> {
        unreachable!()
    }

    async fn create(&self, _: &[u8], _: &BookingRequest) -> Result<Booking, Box<CreateFailure>> {
        unreachable!()
    }

    async fn retrieve(&self, _: &Reference) -> abeds_supplier::Result<Option<Snapshot>> {
        unreachable!()
    }

    async fn cancellation_quote(&self, _: &Reference) -> abeds_supplier::Result<CancelQuote> {
        unreachable!()
    }

    async fn cancel(&self, _: &Reference, _: &str) -> abeds_supplier::Result<CancelResult> {
        Ok(self.result().await)
    }

    fn room_canceller(&self) -> Option<&dyn RoomCanceller> {
        Some(self)
    }
}

#[async_trait]
impl RoomCanceller for Patient {
    async fn cancellation_quote_rooms(&self, _: &Reference, _: &[usize]) -> abeds_supplier::Result<RoomsCancelQuote> {
        unreachable!()
    }

    async fn cancel_rooms(
        &self,
        _: &Reference,
        rooms: &[usize],
        _: &str,
    ) -> Result<RoomsCancelResult, CancelRoomsError> {
        let result = self.result().await;
        let outcome = |&room_index: &usize| RoomCancelOutcome {
            room_index,
            already_cancelled: false,
            result: result.clone(),
        };
        Ok(RoomsCancelResult {
            rooms: rooms.iter().map(outcome).collect(),
            booking_cancelled: false,
            total: result,
        })
    }
}

async fn clean() -> Result<()> {
    run("DELETE FROM own_portal.commerce_attempts WHERE booking_id = 'ABD-BKG-ALONE'").await?;
    run("DELETE FROM own_portal.bookings WHERE booking_id = 'ABD-BKG-ALONE'").await
}

/// A booking of two free rooms, one for 100 and one for 200, at this supplier.
async fn booked(server: &Server, refund: f64) -> Result<Arc<Patient>> {
    clean().await?;
    run("INSERT INTO own_portal.bookings
             (booking_id, itinerary_id, client_id, property_id, checkin_date, checkout_date, status, total_amount,
              refundable, customer_first_name, customer_last_name, customer_email, rooms)
         VALUES ('ABD-BKG-ALONE', '10999000003', 'key-free', 'p1', '2027-02-01', '2027-02-03', 'CONFIRMED', 300, true,
                 'Jane', 'Doe', 'jane@guest.example',
                 '[{\"room_index\": 0, \"adults\": 2, \"total_amount\": 100, \"refundable\": true},
                   {\"room_index\": 1, \"adults\": 2, \"total_amount\": 200, \"refundable\": true}]')")
    .await?;
    run("INSERT INTO own_portal.booking_lines
             (booking_id, supplier_id, supplier_code, supplier_ref_id, supplier_account_id, supplier_reference_context,
              supplier_reference_context_key_version, cost, cost_currency, cost_sar, cost_to_sar_rate, cost_usd,
              cost_to_usd_rate, cost_eur, cost_to_eur_rate)
         SELECT 'ABD-BKG-ALONE', id, code, 'S-1', 7, '\\x00', 1, 80, 'USD', 300, 3.75, 80, 1, 73.6, 0.92
         FROM own_portal.suppliers WHERE code = 'iol'")
    .await?;
    let supplier = Arc::new(Patient {
        refund,
        was_asked: Notify::new(),
        may_answer: Semaphore::new(0),
        cancels: AtomicUsize::new(0),
    });
    let mut connections = Connections::default();
    connections.insert_account(ACCOUNT, 1, true, supplier.clone());
    let connections = Arc::new(connections);
    let service = &server.shop.service;
    service.change(|setup| setup.connections = connections.clone());
    Ok(supplier)
}

async fn cancel(server: &Server, rooms: &str) -> (u16, Value) {
    let target = format!("{TARGET}?room_indexes={rooms}");
    let (status, _, answer) = server.ask("DELETE", &target, "key-free", String::new()).await;
    (status, serde_json::from_str(&answer).unwrap())
}

/// The status of the booking, of its line and of what became of its rooms, and whether the line is claimed.
async fn stored() -> Result<Value> {
    let stored = db::query!(
        "SELECT jsonb_build_array(b.status, l.status, l.cancellation_claim_id IS NOT NULL,
                    (SELECT jsonb_agg(c.room_index || ' ' || c.status ORDER BY c.id)
                     FROM own_portal.booking_room_cancellations c WHERE c.booking_id = b.booking_id))::text
         FROM own_portal.bookings b JOIN own_portal.booking_lines l USING (booking_id)
         WHERE b.booking_id = 'ABD-BKG-ALONE'"
    );
    let stored: Option<String> = stored.scalar().await?;
    Ok(serde_json::from_str(&stored.unwrap())?)
}

/// How many cancellations the audit trail has.
async fn noted() -> Result<i64> {
    let noted = db::query!(
        "SELECT count(*) FROM own_portal.commerce_attempts
         WHERE booking_id = 'ABD-BKG-ALONE' AND operation = 'cancel'"
    );
    Ok(noted.scalar().await?.unwrap_or_default())
}

#[laravel::test(app = made_up::app)]
async fn a_repeated_cancellation_waits_for_the_first(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    // The first request, and what the same and another one are told while it is under way.
    let pending = "the supplier is still processing this request";
    let settling = "a cancellation of this booking is already in progress; it will be settled before another can start";
    for (first, others) in [
        ("", [("", pending), ("1", settling)]),
        ("1", [("1", settling), ("", pending)]),
    ] {
        let supplier = booked(&server, 80.0).await?;
        let repeated = async {
            supplier.was_asked.notified().await;
            let mut answers = Vec::new();
            for (rooms, message) in others {
                answers.push((cancel(&server, rooms).await, message));
            }
            supplier.may_answer.add_permits(9);
            answers
        };
        let (cancelled, answers) = tokio::join!(cancel(&server, first), repeated);

        assert_eq!(cancelled.0, 200, "{}", cancelled.1);
        for ((status, body), message) in answers {
            assert_eq!(status, 409, "after {first:?}: {body}");
            assert_eq!(body["error"]["message"], message, "after {first:?}");
        }
        assert_eq!(supplier.cancels.load(Ordering::Relaxed), 1);
        // Afterwards it is answered from what is stored.
        let (status, again) = cancel(&server, first).await;
        assert_eq!(status, 200, "{again}");
        assert_eq!(again["refund_amount"], cancelled.1["refund_amount"]);
        assert_eq!(supplier.cancels.load(Ordering::Relaxed), 1);
    }
    clean().await
}

#[laravel::test(app = made_up::app)]
async fn cancellations_at_the_same_moment_reach_the_supplier_once(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    for _ in 0..100 {
        let supplier = booked(&server, 80.0).await?;
        supplier.may_answer.add_permits(9);
        let (a, b, c, d) = tokio::join!(
            cancel(&server, "0"),
            cancel(&server, "1"),
            cancel(&server, "0,1"),
            cancel(&server, "")
        );
        let answers = [a, b, c, d];
        assert!(
            answers.iter().all(|(status, _)| [200, 409].contains(status)),
            "{answers:?}"
        );
        let (status, last) = cancel(&server, "").await;
        assert_eq!(status, 200, "{last}");
        // Whatever came first, every room was cancelled once and given back once.
        let refunds = db::query!(
            "SELECT status, cancel_refund_amount::float8 FROM own_portal.bookings WHERE booking_id = 'ABD-BKG-ALONE'"
        );
        let refunds: Option<(String, f64)> = refunds.select_one_as().await?;
        let (status, refund) = refunds.unwrap();
        assert_eq!((status.as_str(), refund), ("CANCELLED", 300.0), "{answers:?}");
        let attempts = noted().await?;
        assert_eq!(attempts, supplier.cancels.load(Ordering::Relaxed) as i64);
        assert!(attempts <= 2, "{answers:?}");
    }
    clean().await
}

#[laravel::test(app = made_up::app)]
async fn a_client_that_hangs_up_has_cancelled(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    for (rooms, refund) in [("", 300.0), ("1", 200.0)] {
        let supplier = booked(&server, 80.0).await?;
        tokio::select! {
            answer = cancel(&server, rooms) => panic!("the supplier has not answered yet: {answer:?}"),
            () = supplier.was_asked.notified() => {}
        }
        supplier.may_answer.add_permits(1);
        let mut tries = 0;
        let again = loop {
            let (status, answer) = cancel(&server, rooms).await;
            if status == 200 {
                break answer;
            }
            assert_eq!(status, 409, "{answer}");
            assert!(tries < 1000, "nobody finished the cancellation");
            tries += 1;
            tokio::time::sleep(Duration::from_millis(2)).await;
        };
        assert_eq!(again["refund_amount"], refund);
        assert_eq!(supplier.cancels.load(Ordering::Relaxed), 1);
        // The note in the audit trail is the last thing that is written.
        while noted().await? == 0 {
            assert!(tries < 1000, "the cancellation is not in the audit trail");
            tries += 1;
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }
    clean().await
}

/// The supplier's refund does not fit its column. Nobody may believe that nothing happened, and the supplier
/// must not be told again.
#[laravel::test(app = made_up::app)]
async fn an_outcome_that_cannot_be_stored_is_unknown(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    let details = [
        json!({"cancellation_outcome": "unknown"}),
        json!({"cancellation_outcome": "unknown", "rooms": [{"outcome": "unknown", "room_index": 1}]}),
    ];
    let left = [
        json!(["CONFIRMED", "CONFIRMED", true, null]),
        json!(["CONFIRMED", "CONFIRMED", true, ["1 unknown"]]),
    ];
    for ((rooms, details), left) in ["", "1"].into_iter().zip(details).zip(left) {
        let supplier = booked(&server, 1e12).await?;
        supplier.may_answer.add_permits(9);

        let (status, answer) = cancel(&server, rooms).await;

        assert_eq!((status, &answer["error"]["details"]), (500, &details));
        assert_eq!(stored().await?, left);
        for rooms in ["", "0", "1"] {
            let (status, answer) = cancel(&server, rooms).await;
            assert_eq!(status, 409, "{answer}");
        }
        assert_eq!(supplier.cancels.load(Ordering::Relaxed), 1);
    }
    let note = "SELECT error_message FROM own_portal.booking_room_cancellations WHERE booking_id = 'ABD-BKG-ALONE'";
    let note: Option<String> = db::default_connection()?.query(note).scalar().await?;
    let note = note.unwrap();
    assert!(note.starts_with("supplier cancelled but recording failed: "), "{note}");
    clean().await
}

/// Cancels while the lines are held back, and lets somebody else cancel the whole booking in between.
async fn overtaken(server: &Server, rooms: &str) -> Result<(u16, Value)> {
    let (is_held, held) = oneshot::channel();
    let other = async {
        db::transaction(async |tx| {
            db::query!(tx, "LOCK TABLE own_portal.booking_lines IN ACCESS EXCLUSIVE MODE")
                .statement()
                .await?;
            is_held.send(()).unwrap();
            for _ in 0..1000 {
                let waiting = db::query!(
                    tx,
                    "SELECT count(*) FROM pg_locks
                     WHERE relation = 'own_portal.booking_lines'::regclass AND NOT granted"
                );
                if waiting.scalar::<i64>().await? > Some(0) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
            db::query!(
                tx,
                "UPDATE own_portal.booking_lines SET is_active = false, status = 'CANCELLED'
                 WHERE booking_id = 'ABD-BKG-ALONE'"
            )
            .update()
            .await?;
            db::query!(
                tx,
                "UPDATE own_portal.bookings
                 SET status = 'CANCELLED', cancel_refund_amount = 250, cancel_penalty_amount = 50
                 WHERE booking_id = 'ABD-BKG-ALONE'"
            )
            .update()
            .await
        })
        .await
    };
    let request = async {
        held.await.unwrap();
        cancel(server, rooms).await
    };
    let (other, answer) = tokio::join!(other, request);
    other?;
    Ok(answer)
}

#[laravel::test(app = made_up::app)]
async fn a_cancellation_that_comes_too_late_reads_the_first(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;

    let supplier = booked(&server, 80.0).await?;
    let (status, answer) = overtaken(&server, "").await?;
    assert_eq!((status, &answer["refund_amount"]), (200, &json!(250)), "{answer}");

    booked(&server, 80.0).await?;
    let (status, answer) = overtaken(&server, "1").await?;
    let reason = &answer["error"]["details"]["reason"];
    assert_eq!((status, reason), (409, &json!("booking_not_active")), "{answer}");

    assert_eq!(supplier.cancels.load(Ordering::Relaxed), 0);
    clean().await
}

/// The booking was cancelled on its last free day, before refunds were kept. Asking today changes nothing.
#[laravel::test(app = made_up::app)]
async fn an_old_cancellation_is_refunded_by_the_terms_of_its_day(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    booked(&server, 80.0).await?;
    run("UPDATE own_portal.bookings
         SET status = 'CANCELLED', updated_at = '2026-03-01T10:00:00Z',
             rooms = '[{\"room_index\": 0, \"adults\": 2, \"total_amount\": 300, \"refundable\": true,
                        \"cancel_penalties\": [{\"start\": \"2026-03-02T00:00:00Z\", \"percent\": 100}]}]'
         WHERE booking_id = 'ABD-BKG-ALONE'")
    .await?;

    let (status, answer) = cancel(&server, "").await;

    assert_eq!((status, &answer["refund_amount"]), (200, &json!(300)), "{answer}");
    clean().await
}

#[laravel::test(app = made_up::app)]
async fn the_first_refund_that_is_written_down_stays(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    booked(&server, 80.0).await?;
    for (refund, penalty) in [(210.0, 90.0), (300.0, 0.0)] {
        let record =
            db::transaction(async |tx| cancellations::record_refund(tx, "ABD-BKG-ALONE", refund, penalty).await);
        assert_eq!(record.await?, Some((210.0, 90.0)));
    }
    clean().await
}

/// That such a room has no refund has to come out before the supplier cancels it.
#[laravel::test(app = made_up::app)]
async fn rooms_without_a_price_are_not_cancelled(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    let supplier = booked(&server, 80.0).await?;
    supplier.may_answer.add_permits(9);

    // Of three rooms the first was given back for nearly the whole price.
    run("UPDATE own_portal.bookings
         SET rooms = '[{\"room_index\": 0, \"adults\": 2, \"total_amount\": 100, \"status\": \"CANCELLED\"},
                       {\"room_index\": 1, \"adults\": 2, \"total_amount\": 100, \"refundable\": true},
                       {\"room_index\": 2, \"adults\": 2, \"total_amount\": 100, \"refundable\": true}]'
         WHERE booking_id = 'ABD-BKG-ALONE'")
    .await?;
    run("INSERT INTO own_portal.booking_room_cancellations
             (booking_id, itinerary_id, line_id, room_index, status, claim_id, sale_amount)
         SELECT booking_id, '10999000003', id, 0, 'cancelled', 'earlier', 250
         FROM own_portal.booking_lines WHERE booking_id = 'ABD-BKG-ALONE'")
    .await?;
    let (status, answer) = cancel(&server, "1").await;
    assert_eq!(status, 500, "{answer}");
    assert_eq!(answer["error"]["details"], Value::Null, "nothing happened: {answer}");
    assert_eq!(
        stored().await?,
        json!(["CONFIRMED", "CONFIRMED", false, ["0 cancelled", "1 released"]])
    );

    // A booking from before the rooms were kept.
    run("UPDATE own_portal.bookings SET rooms = NULL, room_count = 2 WHERE booking_id = 'ABD-BKG-ALONE'").await?;
    let (status, answer) = cancel(&server, "1").await;
    let reason = &answer["error"]["details"]["reason"];
    assert_eq!(reason, "partial_cancellation_not_supported", "{status} {answer}");

    assert_eq!(supplier.cancels.load(Ordering::Relaxed), 0);
    clean().await
}

/// An operator gave the line back and has not settled the room yet.
#[laravel::test(app = made_up::app)]
async fn a_room_nobody_knows_about_is_not_cancelled_again(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    let supplier = booked(&server, 80.0).await?;
    supplier.may_answer.add_permits(9);
    run("INSERT INTO own_portal.booking_room_cancellations
             (booking_id, itinerary_id, line_id, room_index, status, claim_id)
         SELECT booking_id, '10999000003', id, 1, 'unknown', 'earlier'
         FROM own_portal.booking_lines WHERE booking_id = 'ABD-BKG-ALONE'")
    .await?;

    let (status, answer) = cancel(&server, "1").await;

    let reason = &answer["error"]["details"]["reason"];
    assert_eq!((status, reason), (409, &json!("cancellation_in_progress")), "{answer}");
    assert_eq!(supplier.cancels.load(Ordering::Relaxed), 0);
    clean().await
}
