//! The jobs that find out what else tells that two properties are one hotel: the building, the place on a map and the
//! photos. They are started on the console, first over what the Go service has looked at, see `parity/goldens/evidence`, and
//! then over a few made-up properties. Nothing here reaches Google or a host of photos. Needs the test database: see
//! `parity/test-db`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, BufRead as _, BufReader};
use std::path::PathBuf;

use app::testing::configure;
use flate2::read::GzDecoder;
use image::{DynamicImage, ImageFormat, RgbImage};
use laravel::db::{self, AssertSqlSafe};
use laravel::http::client::{self, HttpFake, Request};
use laravel::testing::prelude::*;
use serde::Deserialize;
use serde_json::{Value, json};
use tempfile::NamedTempFile;

fn with_google() -> Application {
    configure().with_env("GOOGLE_PLACES_API_KEY", "made-up").create()
}

fn without_google() -> Application {
    configure().with_env("GOOGLE_PLACES_API_KEY", "").create()
}

fn recorded(file: &str) -> PathBuf {
    [env!("CARGO_MANIFEST_DIR"), "parity/goldens/evidence", file]
        .iter()
        .collect()
}

fn lines(file: &str) -> laravel::Result<Vec<Value>> {
    let lines = BufReader::new(GzDecoder::new(File::open(recorded(file))?)).lines();
    lines.map(|line| Ok(serde_json::from_str(&line?)?)).collect()
}

/// A file as the jobs read it: they know nothing of the compression that we keep it in.
fn unpacked(file: &str) -> laravel::Result<NamedTempFile> {
    let mut plain = NamedTempFile::new()?;
    io::copy(&mut GzDecoder::new(File::open(recorded(file))?), &mut plain)?;
    Ok(plain)
}

fn file_of(text: &str) -> laravel::Result<NamedTempFile> {
    let file = NamedTempFile::new()?;
    fs::write(&file, text)?;
    Ok(file)
}

/// Runs a job to its end, and returns what it has told.
async fn job(app: &Application, command: &str) -> laravel::Result<Value> {
    let done = app.command(command).await;
    done.assert_successful();
    Ok(serde_json::from_str(done.output())?)
}

async fn column(sql: &str) -> laravel::Result<Vec<String>> {
    let rows = db::default_connection()?.query(AssertSqlSafe(sql.to_owned()));
    rows.select_as().await
}

/// What a server of photos sends for each address. It has no others.
fn photos(files: BTreeMap<String, Vec<u8>>) -> HttpFake {
    client::fake()
        .with("*", move |request: &Request| match files.get(request.url()) {
            Some(file) => client::response().body(file.clone()),
            None => client::response().status(404),
        })
        .prevent_stray_requests()
}

/// Go rounds what it has measured, and takes the earth for a ball.
fn is_same(name: &str, theirs: &Value, ours: &Value) -> bool {
    let apart = match name {
        "distance" => 0.15,
        "distance_m" => 0.51,
        "match_score" => 0.000_051,
        _ => 0.0,
    };
    theirs == ours || matches!((theirs.as_f64(), ours.as_f64()), (Some(a), Some(b)) if (a - b).abs() < apart)
}

fn differences(theirs: &[Value], ours: &[Value]) -> String {
    let mut all = String::new();
    if theirs.len() != ours.len() {
        let _ = writeln!(all, "{} rows of Go, {} of ours", theirs.len(), ours.len());
    }
    for (theirs, ours) in theirs.iter().zip(ours) {
        let (theirs, ours) = (theirs.as_object().unwrap(), ours.as_object().unwrap());
        let is_other = theirs.len() != ours.len()
            || theirs
                .iter()
                .any(|(name, value)| !ours.get(name).is_some_and(|ours| is_same(name, value, ours)));
        if is_other {
            let _ = writeln!(all, "Go   {}\nours {}", json!(theirs), json!(ours));
        }
    }
    all
}

#[derive(Deserialize)]
struct Search {
    mask: String,
    question: Value,
    answer: Value,
}

#[laravel::test(app = with_google)]
async fn the_jobs_find_what_the_go_service_finds(app: Application) -> laravel::Result<()> {
    let properties = json!(lines("properties.jsonl.gz")?).to_string();
    for statement in fs::read_to_string(recorded("setup.sql"))?.split(";\n") {
        let with_list = statement.contains("$1");
        let statement = db::default_connection()?.query(AssertSqlSafe(statement.to_owned()));
        match with_list {
            true => statement.bind(&properties).statement().await?,
            false => statement.statement().await?,
        };
    }

    let ids = column("SELECT property_id FROM own_portal.properties").await?;
    let made_up = Vec::from_iter(ids.iter().filter(|id| id.starts_with("parity:")).map(String::as_str)).join("\n");
    let (all, made_up) = (file_of(&ids.join("\n"))?, file_of(&made_up)?);
    let (all, made_up) = (all.path().display(), made_up.path().display());

    let buildings = unpacked("buildings.csv.gz")?;
    let imported = job(
        &app,
        &format!("evidence:import-buildings {}", buildings.path().display()),
    )
    .await?;
    assert_eq!(imported, json!({"imported": 2027, "skipped": 534}));
    for which in [
        "--country jo --all".to_owned(),
        "--country OM --all --suppliers expedia".to_owned(),
        String::new(),
        format!("--only {made_up}"),
    ] {
        job(&app, &format!("evidence:find-buildings {which}")).await?;
    }

    let places = unpacked("places.csv.gz")?;
    let imported = job(&app, &format!("evidence:import-places {}", places.path().display())).await?;
    assert_eq!(imported, json!({"imported": 2568, "skipped": 90}));
    job(&app, &format!("evidence:find-places --only {all}")).await?;

    let searches = lines("google.jsonl.gz")?.into_iter().map(serde_json::from_value);
    let searches: Vec<Search> = searches.collect::<Result<_, _>>()?;
    let google = client::fake()
        .with(
            "https://places.googleapis.com/v1/places:searchText",
            move |request: &Request| {
                let question: Value = serde_json::from_slice(request.body()).unwrap();
                let search = searches.iter().find(|search| search.question == question);
                let search = search.unwrap_or_else(|| panic!("Go never asks {question}"));
                assert!(request.has_header("x-goog-fieldmask", &search.mask));
                client::response().json(search.answer.clone())
            },
        )
        .prevent_stray_requests();
    let asked = recorded("asked.txt");
    job(
        &app,
        &format!("evidence:find-places --google --only {}", asked.display()),
    )
    .await?;
    google.assert_sent_count(46);
    drop(google);

    let mut files = BTreeMap::new();
    for file in fs::read_dir(recorded("photos"))? {
        let file = file?;
        let url = format!("http://photos.example/{}", file.file_name().display());
        files.insert(url, fs::read(file.path())?);
    }
    let hosts = photos(files);
    job(&app, &format!("evidence:hash-photos --only {all}")).await?;
    drop(hosts);

    let rows = db::default_connection()?.query(AssertSqlSafe(fs::read_to_string(recorded("rows.sql"))?));
    let rows: Vec<Value> = rows.select_as().await?;
    let differences = differences(&lines("rows.jsonl.gz")?, &rows);
    assert!(
        differences.is_empty(),
        "{}",
        differences.chars().take(6_000).collect::<String>()
    );
    Ok(())
}

/// A property of Juniper in Hurghada, alone in its hotel, with photos at these addresses.
async fn property(id: &str, name: &str, latitude: f64, photos: &[&str]) -> laravel::Result<()> {
    let photos = photos.iter().map(|url| json!({"links": {"1000px": {"href": url}}}));
    let payload = json!({"images": photos.collect::<Vec<_>>()}).to_string();
    db::query!(
        "INSERT INTO own_portal.properties
             (property_id, name, city, country_code, latitude, longitude, supplier_id, supplier_code, raw_payload)
         SELECT {id}, {name}, 'Hurghada', 'EG', {latitude}, 33.8, id, {id}, {payload}::text::jsonb
         FROM own_portal.suppliers
         WHERE code = 'juniper'"
    )
    .insert()
    .await?;
    db::query!("INSERT INTO own_portal.hotels (hotel_id, primary_property_id, name) VALUES ({id}, {id}, {name})")
        .insert()
        .await?;
    db::query!(
        "INSERT INTO own_portal.hotel_members (property_id, hotel_id, method) VALUES ({id}, {id}, 'auto_singleton')"
    )
    .insert()
    .await?;
    Ok(())
}

/// Lets a day pass since the jobs have looked at anything.
async fn a_day_later() -> laravel::Result<()> {
    for table in ["property_buildings", "property_places"] {
        let sql = format!("UPDATE own_portal.{table} SET resolved_at = resolved_at - interval '1 day'");
        let rows = db::default_connection()?.query(AssertSqlSafe(sql));
        rows.update().await?;
    }
    Ok(())
}

const IN_EGYPT: &str = "--country EG --all";

#[laravel::test(app = without_google)]
async fn a_building_is_looked_for_once_until_the_map_is_read_again(app: Application) -> laravel::Result<()> {
    property("one", "Coral Bay", 27.2, &[]).await?;
    property("two", "Sunrise", 27.4, &[]).await?;
    let find = format!("evidence:find-buildings {IN_EGYPT}");
    let too_early = app.command(&find).await;
    too_early
        .assert_failed()
        .assert_error_output_contains("evidence:import-buildings");

    let map = file_of(
        "id,wkt,name\n\
         hotel,\"POLYGON ((33.7999 27.1999, 33.8001 27.1999, 33.8001 27.2001, 33.7999 27.2001, 33.7999 27.1999))\",Coral\n\
         bench,POINT (33.8 27.4),\n",
    )?;
    let import = format!("evidence:import-buildings {}", map.path().display());
    assert_eq!(job(&app, &import).await?, json!({"imported": 1, "skipped": 1}));

    let found = |inside, none| json!({"properties": 2, "inside": inside, "nearest": 0, "none": none});
    assert_eq!(job(&app, &find).await?, found(1, 1));
    assert_eq!(job(&app, &find).await?, found(0, 0));
    assert_eq!(job(&app, &format!("{find} --again --limit 1")).await?, found(1, 0));

    a_day_later().await?;
    job(&app, &import).await?;
    assert_eq!(job(&app, &find).await?, found(1, 1));

    let runs = column("SELECT mode || ' ' || status FROM own_portal.batch_runs ORDER BY id LIMIT 3").await?;
    let expected = [
        "resolve-buildings failed",
        "import-overture-buildings finished",
        "resolve-buildings finished",
    ];
    assert_eq!(runs, expected);
    Ok(())
}

#[laravel::test(app = without_google)]
async fn a_broken_export_is_refused_with_the_place_of_its_mistake(app: Application) -> laravel::Result<()> {
    let square = "POLYGON ((1 1, 2 1, 2 2, 1 1))";
    for (export, complaint) in [
        ("id,name\n1,Coral\n".to_owned(), "no column \"wkt\""),
        (format!("id,wkt\n1,\"{square}\"\n2,\"{square}"), "line 3"),
        ("id,wkt\n1,\"POLYGON ((1 1, 2 1, 2 2))\"\n".to_owned(), "lines 2 to 2"),
    ] {
        let file = file_of(&export)?;
        let import = format!("evidence:import-buildings {}", file.path().display());
        let refused = app.command(&import).await;
        refused.assert_failed().assert_error_output_contains(complaint);
    }
    Ok(())
}

#[laravel::test(app = without_google)]
async fn nobody_asks_google_without_a_key(app: Application) -> laravel::Result<()> {
    let _nobody = client::fake().prevent_stray_requests();
    property("one", "Coral Bay", 27.2, &[]).await?;

    let refused = app.command(&format!("evidence:find-places --google {IN_EGYPT}")).await;

    refused
        .assert_failed()
        .assert_error_output_contains("GOOGLE_PLACES_API_KEY");
    Ok(())
}

#[laravel::test(app = with_google)]
async fn a_search_that_google_refuses_ends_the_job(app: Application) -> laravel::Result<()> {
    property("one", "Coral Bay", 27.2, &[]).await?;
    property("two", "Sunrise", 27.4, &[]).await?;
    let find = format!("evidence:find-places --google {IN_EGYPT}");

    let refusal = client::fake().with("*", 403);
    app.command(&find).await.assert_failed();
    drop(refusal);
    assert_eq!(
        column("SELECT property_id FROM own_portal.property_places").await?,
        [""; 0]
    );

    // One that comes too early is asked again.
    let answers = client::sequence()
        .push(429)
        .push(503)
        .when_empty(json!({"places": [{"id": "G1"}]}));
    let google = client::fake().with("*", answers);
    let found = job(&app, &find).await?;
    assert_eq!(found["ranked"], 2);
    google.assert_sent_count(4);
    drop(google);

    // An id is good for a year.
    a_day_later().await?;
    let _nobody = client::fake().prevent_stray_requests();
    assert_eq!(job(&app, &find).await?["ranked"], 0);
    Ok(())
}

#[laravel::test(app = without_google)]
async fn a_photo_is_downloaded_once_and_a_lost_one_when_somebody_says_so(app: Application) -> laravel::Result<()> {
    let shown = ["https://photos.example/front.jpg", "https://photos.example/gone.jpg"];
    property("one", "Coral Bay", 27.2, &shown).await?;
    property("two", "Coral Bay Hotel", 27.2, &shown[..1]).await?;
    let hash = format!("evidence:hash-photos {IN_EGYPT}");
    let mut front = io::Cursor::new(Vec::new());
    DynamicImage::from(RgbImage::new(40, 30)).write_to(&mut front, ImageFormat::Jpeg)?;

    let hosts = photos(BTreeMap::from([(shown[0].to_owned(), front.into_inner())]));
    let done = job(&app, &hash).await?;
    assert_eq!(
        done,
        json!({"properties": 2, "looked_at": 2, "known": 0, "downloaded": 2, "ok": 2, "http_error": 1})
    );
    hosts.assert_sent_count(2);

    let done = job(&app, &hash).await?;
    assert_eq!(
        done,
        json!({"properties": 2, "looked_at": 0, "known": 3, "downloaded": 0})
    );
    hosts.assert_sent_count(2);

    let done = job(&app, &format!("{hash} --again")).await?;
    assert_eq!(
        done,
        json!({"properties": 2, "looked_at": 1, "known": 2, "downloaded": 1, "http_error": 1})
    );
    hosts.assert_sent_count(3);
    Ok(())
}
