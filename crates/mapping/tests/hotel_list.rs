//! What our job makes of a supplier's hotel list, against what the Go service makes of the same one. Needs the clone
//! `abeds_catalogue`: see `parity/goldens/hotel_list`.

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs::{self, File};
use std::io::{BufReader, Read as _};
use std::path::{Path, PathBuf};

use abeds_mapping::{HotelList, HotelListSettings, Stage, import_places};
use calamine::{Data, Reader as _, open_workbook_auto};
use flate2::read::GzDecoder;
use laravel::{Application, Result, db};
use serde_json::{Value, json};

const DATABASE: &str = "postgres://postgres@127.0.0.1:5435/abeds_catalogue?options=-c%20jit%3Doff";

/// How many differences a failed comparison shows.
const SHOWN: usize = 20;

/// How many of a hundred hotels have to be the first choice for the hotel in the list. When this was written it was 97.
const FIRST_CHOICES: usize = 95;

fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", DATABASE)
        .create()
}

#[laravel::test(app = app)]
async fn the_same_hotels_are_found() -> Result<()> {
    compare(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../parity/goldens/hotel_list")).await
}

/// The whole reference list, against a recording that is too large to keep. `HOTEL_LIST` is the directory that it is in.
#[laravel::test(app = app)]
#[ignore = "looks for every hotel, which takes long"]
async fn the_same_hotels_are_found_in_the_whole_list() -> Result<()> {
    let directory = env::var("HOTEL_LIST").expect("HOTEL_LIST names the directory of the recording");
    compare(Path::new(&directory)).await
}

async fn compare(recording: &Path) -> Result<()> {
    let folder = tempfile::tempdir()?;
    let unpack = |name: &str, to: &str| -> Result<PathBuf> {
        let to = folder.path().join(to);
        fs::write(&to, unpacked(&recording.join(name))?)?;
        Ok(to)
    };
    let mut settings: Value = serde_json::from_slice(&fs::read(recording.join("settings.json"))?)?;
    settings["input"]["path"] = json!(unpack("list.csv.gz", "list.csv")?);
    settings["data"]["code_hits"] = json!(unpack("code_hits.csv.gz", "code_hits.csv")?);
    settings["work_dir"] = json!(folder.path());
    let settings: HotelListSettings = settings.to_string().parse().map_err(laravel::Error::msg)?;
    let workbook = settings.workbook();
    let list = HotelList::new(settings)?;
    let run = async |stages: &[Stage]| -> Result<()> {
        for stage in stages {
            eprintln!("{}", list.run(*stage).await?);
        }
        Ok(())
    };

    let mut transaction = db::begin().await?;
    transaction
        .scope(async |_| {
            let places = BufReader::new(File::open(unpack("places.csv.gz", "places.csv")?)?);
            import_places(places, &|_| {}).await?;
            run(&Stage::ALL[..5]).await
        })
        .await?;
    transaction.rollback().await?;
    let (first, all) = first_choices(&folder.path().join("03_candidates.json")).await?;
    assert!(
        first * 100 >= all * FIRST_CHOICES,
        "only {first} of {all} hotels are the first choice"
    );
    unpack("answers.json.gz", "arbitration/out/chunk-01.json")?;
    run(&[Stage::Combine, Stage::Web]).await?;
    let asked = asked(&folder.path().join("web"))?;
    unpack("findings.json.gz", "web/out/batch-01.json")?;
    run(&[Stage::Finalize]).await?;

    let mut differences = Vec::new();
    let expected = String::from_utf8_lossy(&unpacked(&recording.join("asked.txt.gz"))?).into_owned();
    let expected = Vec::from_iter(expected.lines());
    if asked != expected {
        differences.push(format!(
            "the web is asked about {} hotels, and by Go about {}",
            asked.len(),
            expected.len()
        ));
    }
    let (go, rust) = (recording.join("workbook.xlsx"), workbook);
    for sheet in ["Summary", "Mapping", "Candidates"] {
        differences.extend(sheet_differences(sheet, &rows(&go, sheet)?, &rows(&rust, sheet)?));
    }
    differences.extend(method_differences(&rows(&go, "Method")?, &rows(&rust, "Method")?));
    let shown = if env::var_os("ALL_DIFFERENCES").is_some() {
        differences.len()
    } else {
        SHOWN
    };
    let first = Vec::from_iter(differences.iter().take(shown).map(String::as_str)).join("\n");
    assert!(differences.is_empty(), "{} differences:\n{first}", differences.len());
    Ok(())
}

/// How many hotels are the first choice, of those that are known and that we have.
///
/// They are known from a run over the same list in another program: its matching, a model that did not know what it thought,
/// and for some the web. Only what all of them agree on counts. Whoever changes how hotels are scored can no longer compare
/// with Go, and then this is what tells whether it got better.
async fn first_choices(choices: &Path) -> Result<(usize, usize)> {
    let ours = abeds_db::market::hotels(&["TR", "CY"].map(str::to_owned)).await?;
    let ours: BTreeSet<String> = ours.into_iter().flat_map(|hotel| hotel.members).collect();
    let reference = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../parity/goldens/hotel_list/reference.tsv.gz");
    let reference = String::from_utf8_lossy(&unpacked(&reference)?).into_owned();
    let known = reference.lines().filter_map(|line| {
        let values = Vec::from_iter(line.split('\t'));
        let [id, .., hotel, _, agreement, verdict, web, _, _] = values[..] else {
            return None;
        };
        let is_known = agreement == "agree" && verdict == "auto_accept" && !["refuted", "absent"].contains(&web);
        let hotel = format!("expedia:{hotel}");
        (is_known && ours.contains(&hotel)).then(|| (id.to_owned(), hotel))
    });
    let known: BTreeMap<String, String> = known.collect();
    let matched: Vec<Value> = serde_json::from_slice(&fs::read(choices)?)?;
    let known = matched
        .iter()
        .filter_map(|row| Some((row, known.get(row["external_id"].as_str()?)?)));
    let is_first = known.map(|(row, hotel)| {
        let members = row["choices"][0]["members"].as_array();
        members.is_some_and(|members| members.iter().any(|member| member == hotel))
    });
    let is_first = Vec::from_iter(is_first);
    Ok((is_first.iter().filter(|is_first| **is_first).count(), is_first.len()))
}

/// The hotels that the web is asked about, in their order.
fn asked(folder: &Path) -> Result<Vec<String>> {
    let mut packets = fs::read_dir(folder)?
        .map(|entry| Ok(entry?.path()))
        .collect::<Result<Vec<_>>>()?;
    packets.retain(|file| file.extension().is_some_and(|ending| ending == "txt"));
    packets.sort();
    let mut asked = Vec::new();
    for packet in packets {
        let text = fs::read_to_string(packet)?;
        asked.extend(
            text.lines()
                .filter_map(|line| line.strip_prefix("### "))
                .map(str::to_owned),
        );
    }
    Ok(asked)
}

fn sheet_differences(sheet: &str, go: &[Vec<Data>], rust: &[Vec<Data>]) -> Vec<String> {
    let mut differences = Vec::new();
    if go.len() != rust.len() {
        differences.push(format!("{sheet} has {} rows, and in Go {}", rust.len(), go.len()));
    }
    let Some(header) = go.first() else {
        return differences;
    };
    let agreement = header.iter().position(|name| *name == "agreement");
    for (number, (go, rust)) in (1..).zip(go.iter().zip(rust)) {
        // Where an id has led to the hotel, Go does not tell what else it knows about it.
        let is_known = agreement.is_some_and(|at| go.get(at).is_some_and(|word| *word == "code_verified"));
        for (at, name) in header.iter().enumerate() {
            let cell = |row: &[Data]| row.get(at).cloned().unwrap_or_default();
            let (go, rust) = (cell(go), cell(rust));
            let is_untold = is_known && text(&go).is_empty();
            if !is_untold && !are_equal(&go, &rust) {
                differences.push(format!("{sheet} {number} {name}: go {go:?}, rust {rust:?}"));
            }
        }
    }
    differences
}

/// What the steps say about themselves is worded differently. The settings and the numberings are the same.
fn method_differences(go: &[Vec<Data>], rust: &[Vec<Data>]) -> Vec<String> {
    let table = |rows: &[Vec<Data>]| -> BTreeMap<String, Vec<String>> {
        let after_the_steps = rows
            .iter()
            .skip_while(|row| !row.iter().all(|cell| text(cell).is_empty()));
        let cells = after_the_steps.map(|row| Vec::from_iter(row.iter().map(text)));
        cells.map(|row| (row[0].clone(), row)).collect()
    };
    let (go, rust) = (table(go), table(rust));
    let names = [
        "algo_min",
        "accept",
        "review",
        "web_review_ceiling",
        "nuitee",
        "juniper",
        "expedia",
        "expedia_rapid",
    ];
    let differ = names
        .iter()
        .filter(|name| !go.contains_key(**name) || go.get(**name) != rust.get(**name));
    differ
        .map(|name| format!("Method {name}: go {:?}, rust {:?}", go.get(*name), rust.get(*name)))
        .collect()
}

fn are_equal(go: &Data, rust: &Data) -> bool {
    match (go, rust) {
        (Data::Float(go), Data::Float(rust)) => (go - rust).abs() < 1e-9,
        _ => text(go) == text(rust),
    }
}

fn text(cell: &Data) -> String {
    cell.to_string()
}

fn rows(workbook: &Path, sheet: &str) -> Result<Vec<Vec<Data>>> {
    let broken = |error: calamine::Error| laravel::Error::msg(error.to_string());
    let sheet = open_workbook_auto(workbook)
        .map_err(broken)?
        .worksheet_range(sheet)
        .map_err(broken)?;
    Ok(sheet.rows().map(<[Data]>::to_vec).collect())
}

fn unpacked(file: &Path) -> Result<Vec<u8>> {
    let mut contents = Vec::new();
    GzDecoder::new(File::open(file)?).read_to_end(&mut contents)?;
    Ok(contents)
}
