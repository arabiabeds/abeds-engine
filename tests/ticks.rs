//! The ticks that finish what no request finishes. What they do is compared with the Go service in
//! `crates/partner-api/tests/follow_up.rs`. Needs the test database: see `parity/test-db`.

use laravel::db;
use laravel::testing::prelude::*;

fn switched_off() -> Application {
    with("off")
}

fn switched_on() -> Application {
    with(" On ")
}

fn with(switch: &str) -> Application {
    app::testing::configure().with_env("BOOKING_RECONCILE", switch).create()
}

/// A create whose process died, and a change to a booking that failed.
async fn write_unfinished() -> laravel::Result<()> {
    db::query!(
        "INSERT INTO own_portal.bookings (booking_id, itinerary_id, property_id, checkin_date, checkout_date, status,
             total_amount, customer_first_name, customer_last_name, customer_email, created_at)
         VALUES ('B-1', '1', 'made-up', '2027-06-01', '2027-06-03', 'BOOKING', 100, 'Jane', 'Doe', '', now() - interval '1 hour'),
                ('B-2', '2', 'made-up', '2027-06-01', '2027-06-03', 'FAILED', 100, 'Jane', 'Doe', '', now())"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO own_portal.booking_changes (change_id, client_id, status, old_itinerary_id, new_itinerary_id)
         VALUES ('C-1', 'client', 'awaiting_new_confirmation', '3', '2')"
    )
    .insert()
    .await?;
    Ok(())
}

async fn statuses() -> laravel::Result<(String, String)> {
    let booking = db::query!("SELECT status FROM own_portal.bookings WHERE booking_id = 'B-1'");
    let booking = booking.scalar::<String>().await?;
    let change = db::query!("SELECT status FROM own_portal.booking_changes WHERE change_id = 'C-1'");
    let change = change.scalar::<String>().await?;
    Ok((booking.unwrap(), change.unwrap()))
}

#[laravel::test(app = switched_on)]
async fn unfinished_bookings_are_finished_where_that_is_switched_on(app: Application) -> laravel::Result<()> {
    write_unfinished().await?;

    app.tick("follow-up-open-creates").await?;
    app.tick("follow-up-bookings").await?;

    assert_eq!(statuses().await?, ("FAILED".to_owned(), "failed".to_owned()));
    Ok(())
}

#[laravel::test(app = switched_off)]
async fn another_service_can_be_the_one_that_finishes_them(app: Application) -> laravel::Result<()> {
    write_unfinished().await?;

    app.tick("follow-up-open-creates").await?;
    app.tick("follow-up-bookings").await?;

    let untouched = ("BOOKING".to_owned(), "awaiting_new_confirmation".to_owned());
    assert_eq!(statuses().await?, untouched);
    Ok(())
}

/// A tick looks for its services only when it runs, so a missing one would show in the log of the server and nowhere
/// else. The other ticks run in the tests of what they do.
#[laravel::test(app = switched_off)]
async fn ticks_that_no_other_test_runs_find_their_services(app: Application) -> laravel::Result<()> {
    for tick in [
        "send-webhooks",
        "forget-old-searches",
        "count-mapping",
        "delete-old-session-logs",
        "flush-session-log",
    ] {
        app.tick(tick).await?;
    }
    Ok(())
}
