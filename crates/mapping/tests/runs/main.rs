//! What the jobs make of the catalogue of the clone, against what the Go service makes of the same one: first on paper, then
//! for real. Everything that they write is taken back. Needs the clone `abeds_catalogue`: see `parity/goldens/matching_runs`.

mod recording;

use std::env;
use std::path::Path;

use abeds_mapping::{Annotation, DestinationRun, Folds, HotelPolicy, HotelRun, Legs, Queue, RoomRun};
use laravel::db::{self, AssertSqlSafe};
use laravel::{Application, Result};

use crate::recording::{Recording, compare, compare_on_paper};

/// The jobs lock the same rows, so they take turns.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const DATABASE: &str = "postgres://postgres@127.0.0.1:5435/abeds_catalogue?options=-c%20jit%3Doff";

fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", DATABASE)
        .create()
}

#[laravel::test(app = app)]
async fn the_same_hotels_are_found_and_merged() -> Result<()> {
    let recording = Recording::of("hotels");
    let hotels = recording.text("sample.sql")?;
    let hotels = db::default_connection()?.query(AssertSqlSafe(hotels)).select_as();
    match_hotels(&recording, Some(hotels.await?)).await
}

/// All hotels of the clone, against a recording that is too large to keep. `HOTEL_RUN` is the directory that it is in.
#[laravel::test(app = app)]
#[ignore = "looks at every hotel, which takes long"]
async fn the_same_hotels_are_found_in_the_whole_catalogue() -> Result<()> {
    let directory = env::var("HOTEL_RUN").expect("HOTEL_RUN names the directory of the recording");
    match_hotels(&Recording::of("hotels").written_to(Path::new(&directory)), None).await
}

async fn match_hotels(recording: &Recording, among: Option<Vec<String>>) -> Result<()> {
    let run = HotelRun {
        legs: Legs::All,
        propose_from: 0.75,
        policy: HotelPolicy {
            merge_from: Some(0.95),
            classes: Vec::new(),
        },
        limit: None,
        among,
        lookups: 1,
        queue: Queue::First,
        retires: false,
    };
    let _turn = TURN.lock().await;
    compare(recording, async |purpose| {
        let done = run.run(purpose, &|_, _| {}).await?;
        Ok(format!("{done:?}"))
    })
    .await
}

#[laravel::test(app = app)]
async fn the_same_is_found_out_about_the_hotels_that_wait() -> Result<()> {
    let run = Annotation {
        legs: Legs::All,
        limit: None,
        lookups: 1,
    };
    let _turn = TURN.lock().await;
    compare_on_paper(&Recording::of("hotels"), "waiting.jsonl.gz", async |purpose| {
        Ok(format!("{:?}", run.run(purpose, &|_| {}).await?))
    })
    .await
}

#[laravel::test(app = app)]
async fn the_same_zones_become_the_same_regions() -> Result<()> {
    let run = DestinationRun {
        leg: "juniper/expedia".parse().unwrap(),
        merge_from: Some(0.95),
    };
    let _turn = TURN.lock().await;
    compare(&Recording::of("destinations"), async |purpose| {
        Ok(format!("{:?}", run.run(purpose).await?))
    })
    .await
}

#[laravel::test(app = app)]
async fn the_same_rooms_are_folded_and_merged() -> Result<()> {
    let run = RoomRun {
        folds: Folds {
            by_rate_code: vec!["hyperguest".to_owned()],
            identical: vec!["expedia".to_owned()],
            by_name: vec!["juniper".to_owned()],
            similar_from: 0.9,
            by_board: vec!["hyperguest".to_owned()],
            limit: None,
        },
        merge_from: Some(0.95),
        hold: Vec::new(),
        limit: None,
        workers: 1,
    };
    let _turn = TURN.lock().await;
    compare(&Recording::of("rooms"), async |purpose| {
        Ok(format!("{:?}", run.run(purpose, &|_, _| {}).await?))
    })
    .await
}
