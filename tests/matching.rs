//! The jobs that find what is the same at two suppliers, started on the console over a few made-up hotels, rooms and
//! regions. What they make of real ones is compared with the Go service in `crates/mapping/tests/runs`. Needs the test
//! database and the clone `abeds_catalogue`: see `parity/test-db` and `parity/goldens/catalogue`.

use abeds_db::batch_runs::{self, End, Job};
use abeds_db::canonical_merges::Entity;
use abeds_db::mapping_proposals;
use app::testing::create;
use laravel::console::Signal;
use laravel::testing::prelude::*;
use laravel::{db, process, task};
use serde_json::Value;

/// A hotel of ours with one property of a supplier. The two have the same id.
async fn hotel(supplier: &str, id: &str, name: &str, latitude: f64, phone: &str) -> laravel::Result<()> {
    db::query!(
        "INSERT INTO own_portal.suppliers (name, status, code, organization_id)
         SELECT {supplier}, 'active', {supplier}, 1
         WHERE NOT EXISTS (SELECT 1 FROM own_portal.suppliers WHERE code = {supplier})"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO own_portal.properties
             (property_id, name, city, country_code, latitude, longitude, phone, supplier_id, supplier_code)
         SELECT {id}, {name}, 'Hurghada', 'EG', {latitude}, 33.8, {phone}, id, {id}
         FROM own_portal.suppliers
         WHERE code = {supplier}"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO own_portal.hotels (hotel_id, primary_property_id, name, city, country_code, latitude, longitude)
         VALUES ({id}, {id}, {name}, 'Hurghada', 'EG', {latitude}, 33.8)"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO own_portal.hotel_members (property_id, hotel_id, method) VALUES ({id}, {id}, 'auto_singleton')"
    )
    .insert()
    .await?;
    Ok(())
}

/// A room of a property, and the room of ours that it is. The two have the same id.
async fn room(property: &str, id: &str, name: &str) -> laravel::Result<()> {
    db::query!(
        "INSERT INTO own_portal.rooms (room_id, property_id, name, supplier_id, supplier_code)
         SELECT {id}, property_id, {name}, supplier_id, {id} FROM own_portal.properties WHERE property_id = {property}"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO own_portal.hotel_rooms (room_id, hotel_id, primary_source_room_id, name)
         SELECT {id}, hotel_id, {id}, {name} FROM own_portal.hotel_members WHERE property_id = {property}"
    )
    .insert()
    .await?;
    db::query!("INSERT INTO own_portal.hotel_room_members (source_room_id, room_id) VALUES ({id}, {id})")
        .insert()
        .await?;
    Ok(())
}

/// Two suppliers that both sell the Coral Bay. Whether their Sunrise is one hotel as well is not certain.
async fn two_suppliers() -> laravel::Result<()> {
    hotel("one", "H1", "Coral Bay Hotel", 27.2, "+20 65 1234567").await?;
    hotel("two", "H2", "Coral Bay Hotel", 27.2001, "+20 65 1234567").await?;
    hotel("one", "H3", "Sunrise Garden Beach Resort", 27.4, "").await?;
    hotel("two", "H4", "Sunrise Garden Resort", 27.4004, "").await
}

/// The waiting and the decided pairs, each with its status.
async fn queue() -> laravel::Result<Vec<(String, String, String)>> {
    db::query!("SELECT id_a, id_b, status FROM own_portal.mapping_proposals ORDER BY id_a, id_b")
        .select_as()
        .await
}

fn pair(a: &str, b: &str, status: &str) -> (String, String, String) {
    (a.to_owned(), b.to_owned(), status.to_owned())
}

#[laravel::test(app = create)]
async fn a_hotel_that_two_suppliers_sell_becomes_one(app: Application) -> laravel::Result<()> {
    two_suppliers().await?;

    let done = app.command("match:hotels --pairs one/two").await;
    done.assert_successful().assert_output_contains(r#""merged": 1"#);

    assert_eq!(
        queue().await?,
        [pair("H1", "H2", "auto_applied"), pair("H3", "H4", "pending")]
    );
    let of_one_hotel =
        db::query!("SELECT count(DISTINCT hotel_id) FROM own_portal.hotel_members WHERE property_id < 'H3'");
    assert_eq!(of_one_hotel.scalar::<i64>().await?, Some(1));
    let run = batch_runs::newest(1).await?.remove(0);
    assert_eq!(
        (run.mode.as_str(), run.status.as_str(), run.dry_run),
        ("match", "finished", false)
    );
    let evidence = db::query!("SELECT leg, run_id FROM own_portal.mapping_proposal_evidence ORDER BY id_a");
    assert_eq!(
        evidence.select_as::<(String, Option<i64>)>().await?,
        [
            ("one/two".to_owned(), Some(run.id)),
            ("one/two".to_owned(), Some(run.id))
        ]
    );
    Ok(())
}

/// Three suppliers sell the Coral Bay. Two of its pairs have a hotel in common, so only one can be merged at a time.
async fn three_suppliers() -> laravel::Result<()> {
    two_suppliers().await?;
    hotel("three", "H5", "Coral Bay Hotel", 27.2002, "+20 65 1234567").await
}

/// Of how many hotels the properties of the Coral Bay are.
async fn coral_bays() -> laravel::Result<Option<i64>> {
    db::query!(
        "SELECT count(DISTINCT hotel_id) FROM own_portal.hotel_members WHERE property_id IN ('H1', 'H2', 'H5', 'H6')"
    )
    .scalar()
    .await
}

#[laravel::test(app = create)]
async fn a_hotel_that_three_suppliers_sell_becomes_one_in_one_run(app: Application) -> laravel::Result<()> {
    three_suppliers().await?;

    let done = app.command("match:hotels").await;
    done.assert_successful()
        .assert_output_contains(r#""passes": 2"#)
        .assert_output_contains(r#""merged": 2"#)
        .assert_output_missing("touched");
    assert_eq!(coral_bays().await?, Some(1));
    Ok(())
}

#[laravel::test(app = create)]
async fn a_run_goes_on_after_a_merge_from_the_queue_too(app: Application) -> laravel::Result<()> {
    three_suppliers().await?;
    app.command("match:hotels --limit 100").await.assert_successful();
    hotel("four", "H6", "Coral Bay Hotel", 27.2003, "+20 65 1234567").await?;

    let done = app.command("match:hotels").await;
    done.assert_successful().assert_output_contains(r#""passes": 2"#);
    assert_eq!(coral_bays().await?, Some(1));
    Ok(())
}

#[laravel::test(app = create)]
async fn a_run_with_a_limit_goes_over_the_suppliers_once(app: Application) -> laravel::Result<()> {
    three_suppliers().await?;

    let done = app.command("match:hotels --limit 100").await;
    done.assert_successful()
        .assert_output_contains(r#""passes": 1"#)
        .assert_output_contains(r#""touched": "#);
    assert_eq!(coral_bays().await?, Some(2));
    Ok(())
}

/// The legs that the newest job says it has gone over in full.
async fn told_legs() -> laravel::Result<Value> {
    let run = batch_runs::newest(1).await?.remove(0);
    let summary: Value = serde_json::from_str(run.summary.expect("a finished job has a summary").get())?;
    Ok(summary["Matching run complete"]["legs"].clone())
}

#[laravel::test(app = create)]
async fn a_supplier_is_held_against_all_that_have_hotels(app: Application) -> laravel::Result<()> {
    two_suppliers().await?;
    app.command("match:hotels --limit 1 --no-merge")
        .await
        .assert_successful();
    assert_eq!(told_legs().await?, "", "it has not looked at all hotels");

    app.command("match:hotels --supplier one").await.assert_successful();
    assert_eq!(told_legs().await?, "two/one");
    assert_eq!(
        queue().await?,
        [pair("H1", "H2", "auto_applied"), pair("H3", "H4", "pending")]
    );

    // It would look as if there was nothing to do otherwise.
    app.command("match:hotels --supplier three").await.assert_failed();
    assert_eq!(batch_runs::newest(1).await?[0].status, "failed");
    Ok(())
}

#[laravel::test(app = create)]
async fn all_jobs_run_in_their_order_until_one_fails(app: Application) -> laravel::Result<()> {
    let program = std::env::current_exe()?.display().to_string();
    let step = |arguments: &str| format!("{program} {arguments}");

    let processes = process::fake();
    app.command("match:all --supplier one").await.assert_successful();
    processes.assert_ran_in_order([
        step("match:hotels --lookups 4 --supplier one"),
        step("match:rooms"),
        step("match:destinations"),
    ]);
    drop(processes);

    let processes = process::fake().with("* match:rooms", process::result().exit_code(1));
    app.command("match:all").await.assert_failed();
    processes.assert_ran_in_order([step("match:hotels --lookups 4"), step("match:rooms")]);
    Ok(())
}

/// A row as a job has that works beside this one.
async fn another_job(mode: &str, dry_run: bool) -> laravel::Result<i64> {
    batch_runs::start(&Job {
        mode,
        args: &[],
        dry_run,
        host: "",
        container: "",
        image: "",
        version: "",
        pid: 1,
    })
    .await
}

#[laravel::test(app = create)]
async fn a_job_that_merges_waits_for_the_one_before_it(app: Application) -> laravel::Result<()> {
    two_suppliers().await?;
    let ahead = another_job("match-rooms", false).await?;
    let file = tempfile::NamedTempFile::new()?;
    let command = format!("match:hotels --pairs one/two --dry-run {}", file.path().display());
    let dry_run = async { app.command(&command).await };
    task::timeout(4.seconds(), dry_run).await?.assert_successful();

    let work = app.command("match:hotels --pairs one/two");
    let meanwhile = async {
        task::sleep(1.second()).await;
        let merged = queue().await?;
        batch_runs::finish(ahead, &End::default()).await?;
        Ok::<_, laravel::Error>(merged)
    };
    let (done, meanwhile) = task::join!(work, meanwhile);
    assert!(meanwhile?.is_empty());
    done.assert_successful().assert_output_contains(r#""merged": 1"#);
    Ok(())
}

#[laravel::test(app = create)]
async fn a_job_does_not_wait_for_one_that_cannot_be_in_its_way(app: Application) -> laravel::Result<()> {
    two_suppliers().await?;
    another_job("hash-images", false).await?;
    another_job("match", true).await?;
    let dead = another_job("match", false).await?;
    db::query!("UPDATE own_portal.batch_runs SET heartbeat_at = now() - interval '6 minutes' WHERE id = {dead}")
        .update()
        .await?;

    let work = app.command("match:hotels --pairs one/two");
    let done = task::select! {
        done = work => Some(done),
        () = task::sleep(4.seconds()) => None,
    };
    done.expect("it does not wait").assert_successful();
    Ok(())
}

#[laravel::test(app = create)]
async fn a_dry_run_writes_a_file_and_nothing_else(app: Application) -> laravel::Result<()> {
    two_suppliers().await?;
    let file = tempfile::NamedTempFile::new()?;

    let command = format!("match:hotels --pairs one/two --dry-run {}", file.path().display());
    app.command(&command).await.assert_successful();

    let lines = std::fs::read_to_string(file.path())?;
    let lines: Vec<Value> = lines.lines().map(serde_json::from_str).collect::<Result<_, _>>()?;
    let seen: Vec<(&Value, &Value)> = lines.iter().map(|line| (&line["source"], &line["auto"])).collect();
    assert_eq!(seen, [(&"H1".into(), &true.into()), (&"H3".into(), &false.into())]);
    assert!(queue().await?.is_empty());
    assert!(batch_runs::newest(1).await?[0].dry_run);
    Ok(())
}

#[laravel::test(app = create)]
async fn a_pair_that_nobody_finds_any_more_leaves_the_queue(app: Application) -> laravel::Result<()> {
    two_suppliers().await?;
    hotel("three", "H5", "Sunrise Garden Beach", 27.4001, "").await?;
    app.command("match:hotels --pairs one/two,three/two --no-merge")
        .await
        .assert_successful();
    let waiting = [
        pair("H1", "H2", "pending"),
        pair("H3", "H4", "pending"),
        pair("H4", "H5", "pending"),
    ];
    assert_eq!(queue().await?, waiting);

    // Both are called differently now, but only one of the two suppliers is looked at again.
    db::query!("UPDATE own_portal.properties SET name = 'Blue Lagoon' WHERE property_id IN ('H3', 'H5')")
        .update()
        .await?;
    db::query!("UPDATE own_portal.mapping_proposal_evidence SET annotated_at = annotated_at - interval '1 day'")
        .update()
        .await?;
    app.command("match:hotels --pairs one/two --retire")
        .await
        .assert_successful();
    let left = [
        pair("H1", "H2", "auto_applied"),
        pair("H3", "H4", "superseded"),
        pair("H4", "H5", "pending"),
    ];
    assert_eq!(queue().await?, left);
    Ok(())
}

#[laravel::test(app = create)]
async fn a_later_look_at_the_queue_writes_only_what_is_known_about_a_pair(app: Application) -> laravel::Result<()> {
    two_suppliers().await?;
    app.command("match:hotels --pairs one/two --no-merge")
        .await
        .assert_successful();
    let waiting = async || mapping_proposals::pending_from(Entity::Hotel, 0.0).await;
    let before = waiting().await?;

    // The two have different names now, and the other pair has lost a hotel.
    db::query!("UPDATE own_portal.properties SET name = 'Blue Lagoon' WHERE property_id = 'H2'")
        .update()
        .await?;
    db::query!("DELETE FROM own_portal.hotel_members WHERE hotel_id = 'H4'")
        .delete()
        .await?;
    let done = app.command("match:annotate --pairs one/two").await;
    done.assert_successful().assert_output_contains(r#""without_leg": 1"#);

    assert_eq!(waiting().await?, before);
    let evidence = db::query!("SELECT leg, reached, score FROM own_portal.mapping_proposal_evidence ORDER BY id_a");
    let evidence: Vec<(String, bool, f64)> = evidence.select_as().await?;
    let [found, lost] = &evidence[..] else {
        panic!("two pairs wait, and {} have evidence", evidence.len());
    };
    assert_eq!((found.0.as_str(), found.1), ("one/two", true));
    assert!(found.2 < before[0].score, "{found:?} looks as good as {:?}", before[0]);
    assert_eq!((lost.0.as_str(), lost.1), ("", false));
    Ok(())
}

#[laravel::test(app = create)]
async fn what_an_operator_has_rejected_is_neither_merged_nor_proposed(app: Application) -> laravel::Result<()> {
    two_suppliers().await?;
    app.command("match:hotels --pairs one/two --no-merge")
        .await
        .assert_successful();
    db::query!("UPDATE own_portal.mapping_proposals SET status = 'rejected' WHERE id_a = 'H1'")
        .update()
        .await?;

    // A run that has read the queue before the operator said so finds nothing to merge.
    let seen = db::transaction(async |tx| mapping_proposals::lock_pending(tx, Entity::Hotel, "H1", "H2").await);
    assert_eq!(seen.await?, None);
    app.command("match:hotels --pairs one/two").await.assert_successful();
    assert_eq!(
        queue().await?,
        [pair("H1", "H2", "rejected"), pair("H3", "H4", "pending")]
    );
    Ok(())
}

/// The tests share one connection with everything they start, and a job that is stopped loses the one that it waits for. So
/// this one works on the clone, for suppliers that nobody knows.
fn on_the_clone() -> Application {
    app::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_ENV", "testing"),
            ("CACHE_STORE", "memory"),
            ("DATABASE_URL", "postgres://postgres@127.0.0.1:5435/abeds_catalogue"),
            ("OTEL_SDK_DISABLED", "true"),
            ("SESSION_LOG_DIR", "off"),
        ])
        .create()
}

#[laravel::test(app = on_the_clone)]
async fn a_job_that_is_stopped_says_so(app: Application) -> laravel::Result<()> {
    let last = db::query!("SELECT coalesce(max(id), 0) FROM own_portal.batch_runs")
        .scalar::<i64>()
        .await?;

    let command = "match:hotels --pairs nobody/nothing --skip-queue";
    let stopped = app.command(command).sends_signal(Signal::Terminate).await;

    let run = db::query!("DELETE FROM own_portal.batch_runs WHERE id > {last} RETURNING status, error, signal");
    let run: Vec<(String, String, String)> = run.select_as().await?;
    stopped.assert_exit_code(130);
    let said = (
        "failed".to_owned(),
        "interrupted by SIGTERM".to_owned(),
        "SIGTERM".to_owned(),
    );
    assert_eq!(run, [said]);
    Ok(())
}

#[laravel::test(app = create)]
async fn rooms_are_folded_at_one_supplier_before_they_are_compared_with_another(
    app: Application,
) -> laravel::Result<()> {
    hotel("one", "H1", "Coral Bay Hotel", 27.2, "").await?;
    hotel("two", "H2", "Coral Bay Hotel", 27.2, "").await?;
    db::query!("UPDATE own_portal.hotel_members SET hotel_id = 'H1'")
        .update()
        .await?;
    // While the first supplier has two rooms with this name, nobody knows which of them the second supplier means.
    room("H1", "R1", "Deluxe").await?;
    room("H1", "R2", "DELUXE").await?;
    room("H2", "R3", "Deluxe").await?;
    room("H1", "R4", "Family Suite, Garden Side").await?;
    room("H2", "R5", "Family Suite, Garden Sides").await?;
    let folds = "--by-rate-code= --identical= --by-board=";

    let done = app
        .command(&format!("match:rooms --by-name one {folds} --hold similar_name"))
        .await;
    done.assert_successful().assert_output_contains(r#""absorbed": 1"#);

    assert_eq!(
        queue().await?,
        [pair("R1", "R3", "auto_applied"), pair("R4", "R5", "pending")]
    );
    let rooms = db::query!("SELECT source_room_id, room_id FROM own_portal.hotel_room_members ORDER BY source_room_id");
    let rooms: Vec<(String, String)> = rooms.select_as().await?;
    let rooms: Vec<(&str, &str)> = rooms.iter().map(|(theirs, ours)| (&**theirs, &**ours)).collect();
    assert_eq!(
        rooms,
        [("R1", "R1"), ("R2", "R1"), ("R3", "R1"), ("R4", "R4"), ("R5", "R5")]
    );
    assert_eq!(batch_runs::newest(1).await?[0].mode, "match-rooms");
    Ok(())
}

#[laravel::test(app = create)]
async fn a_zone_becomes_the_region_with_its_name_and_its_hotels(app: Application) -> laravel::Result<()> {
    // Three hotels that both suppliers sell.
    for (id, other) in [("H1", "P1"), ("H2", "P2"), ("H3", "P3")] {
        hotel("one", id, id, 27.2, "").await?;
        hotel("two", other, id, 27.2, "").await?;
        db::query!("UPDATE own_portal.hotel_members SET hotel_id = {id} WHERE property_id = {other}")
            .update()
            .await?;
    }
    for (region, supplier, kind) in [
        ("Z", "one", "zone"),
        ("R", "two", "city"),
        ("S", "two", "train_station"),
    ] {
        db::query!(
            "INSERT INTO own_portal.regions (region_id, type, name, supplier_id, supplier_code)
             SELECT {region}, {kind}, 'Hurghada', id, {region} FROM own_portal.suppliers WHERE code = {supplier}"
        )
        .insert()
        .await?;
        db::query!(
            "INSERT INTO own_portal.destinations (destination_id, primary_region_id) VALUES ({region}, {region})"
        )
        .insert()
        .await?;
        db::query!(
            "INSERT INTO own_portal.destination_members (region_id, destination_id) VALUES ({region}, {region})"
        )
        .insert()
        .await?;
    }
    db::query!(
        "INSERT INTO own_portal.region_properties (region_id, property_id)
         SELECT region, property FROM unnest(ARRAY['R', 'S']) region, unnest(ARRAY['P1', 'P2', 'P3']) property"
    )
    .insert()
    .await?;

    let done = app.command("match:destinations --pair one/two").await;
    done.assert_successful().assert_output_contains(r#""merged": 1"#);

    assert_eq!(queue().await?, [pair("Z", "R", "auto_applied")]);
    assert_eq!(batch_runs::newest(1).await?[0].mode, "match-destinations");
    Ok(())
}
