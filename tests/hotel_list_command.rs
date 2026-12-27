//! The hotel list of a supplier on the console, from its file to the workbook, with the answers of the two agents in between.
//! What the job makes of thousands of hotels is compared with the Go service in `crates/mapping/tests/hotel_list.rs`. Needs
//! the test database: see `parity/test-db`.

use std::fs;
use std::path::Path;

use app::testing::create;
use calamine::{Reader as _, open_workbook_auto};
use laravel::db;
use laravel::testing::prelude::*;
use serde_json::{Value, json};
use tempfile::TempDir;

/// Three hotels of ours on the Aegean, each sold by one supplier under the code of its id.
async fn our_hotels() -> laravel::Result<()> {
    for (id, name, city, latitude, longitude, phone) in [
        (
            "H1",
            "Güllü Konakları",
            "Selçuk",
            37.942384,
            27.433741,
            "+90 232 898 31 31",
        ),
        ("H2", "Sirince Bag Evleri", "Selçuk", 37.9431, 27.4342, ""),
        ("H3", "Semsan Hotel", "İstanbul", 41.054813, 28.997175, ""),
    ] {
        db::query!(
            "INSERT INTO own_portal.properties
                 (property_id, name, city, country_code, latitude, longitude, phone, supplier_id, supplier_code)
             SELECT {id}, {name}, {city}, 'TR', {latitude}, {longitude}, {phone}, id, {id}
             FROM own_portal.suppliers
             WHERE code = 'expedia'"
        )
        .insert()
        .await?;
        db::query!(
            "INSERT INTO own_portal.hotels (hotel_id, primary_property_id, name, city, country_code, latitude, longitude)
             VALUES ({id}, {id}, {name}, {city}, 'TR', {latitude}, {longitude})"
        )
        .insert()
        .await?;
        db::query!(
            "INSERT INTO own_portal.hotel_members (property_id, hotel_id, method) VALUES ({id}, {id}, 'auto_singleton')"
        )
        .insert()
        .await?;
    }
    Ok(())
}

/// A folder with the settings of a supplier and its list. The positions have lost their decimal points.
fn supplier(columns: Value) -> laravel::Result<TempDir> {
    let folder = tempfile::tempdir()?;
    let list = "Id;Name;Lat;Lon;Town\n\
                162015;Gullu Konaklari;37942333;27434544;\n\
                162016;Sirince Evleri;379431;274342;\n\
                162017;Semsan Otel;;;Istanbul\n\
                162018;Kleopatra Beach;36,55;32,01;\n";
    fs::write(folder.path().join("list.csv"), list)?;
    let settings = json!({
        "supplier": "acme",
        "input": {"path": folder.path().join("list.csv"), "delimiter": ";", "columns": columns},
        "countries": ["TR"],
        "work_dir": folder.path().join("work"),
    });
    fs::write(folder.path().join("acme.json"), settings.to_string())?;
    Ok(folder)
}

fn usual_columns() -> Value {
    json!({"external_id": "id", "name": "name", "lat": "lat", "lon": "lon", "city": "town"})
}

fn command(folder: &TempDir, options: &str) -> String {
    format!(
        "match:hotel-list {} {options}",
        folder.path().join("acme.json").display()
    )
}

/// What the workbook says about each hotel: its id, the hotel of ours, the confidence and the verdict.
fn results(work: &Path) -> laravel::Result<Vec<[String; 4]>> {
    let broken = |error: calamine::Error| laravel::Error::msg(error.to_string());
    let mut workbook = open_workbook_auto(work.join("acme-mapping.xlsx")).map_err(broken)?;
    let mapping = workbook.worksheet_range("Mapping").map_err(broken)?;
    let header = Vec::from_iter(mapping.rows().next().into_iter().flatten().map(ToString::to_string));
    let columns = ["external_id", "final_hotel_id", "final_confidence", "verdict"];
    let at = columns.map(|name| header.iter().position(|other| other == name).unwrap());
    Ok(mapping
        .rows()
        .skip(1)
        .map(|row| at.map(|at| row[at].to_string()))
        .collect())
}

fn result(id: &str, hotel: &str, confidence: &str, verdict: &str) -> [String; 4] {
    [id, hotel, confidence, verdict].map(str::to_owned)
}

#[laravel::test(app = create)]
async fn a_list_becomes_a_workbook_with_the_help_of_two_agents(app: Application) -> laravel::Result<()> {
    our_hotels().await?;
    let folder = supplier(usual_columns())?;
    let work = folder.path().join("work");

    let done = app.command(&command(&folder, "")).await;
    done.assert_successful()
        .assert_output_contains("normalize: 4 supplier rows parsed and anchored")
        .assert_output_contains("acme-mapping.xlsx");
    let alone = results(&work)?;
    assert_eq!(alone[0][1], "H1");
    assert_eq!(alone[3], result("162018", "", "0", "no_match"));

    // The first agent agrees about one hotel and not about another.
    let packet = fs::read_to_string(work.join("arbitration/chunk-01.txt"))?;
    assert!(
        packet.starts_with("#162015 | Gullu Konaklari | @37.942333,27.434544\n   H1: Güllü Konakları | Selçuk, TR | ")
    );
    let answers = json!({
        "162015": {"hotel_id": "H1", "confidence": 95, "reason": "same name"},
        "162016": {"hotel_id": "H2", "confidence": 60, "reason": "maybe"},
        "162017": {"hotel_id": "H3", "confidence": 90, "reason": "same name and town"},
    });
    fs::write(work.join("arbitration/out/chunk-01.json"), answers.to_string())?;
    app.command(&command(&folder, "--stage web,combine"))
        .await
        .assert_successful();
    let both = results(&work)?;
    assert_eq!([&*both[0][1], &*both[0][3]], ["H1", "auto_accept"]);

    // The second one has looked up what is still uncertain.
    let packet = fs::read_to_string(work.join("web/batch-01.txt"))?;
    assert!(
        packet.contains("### 162016\n") && !packet.contains("### 162015\n"),
        "{packet}"
    );
    let findings = json!({"162016": {"verdict": "refuted", "hotel_id": "H2", "note": "another street"}});
    fs::write(work.join("web/out/batch-01.json"), findings.to_string())?;
    app.command(&command(&folder, "--stage finalize"))
        .await
        .assert_successful()
        .assert_output_contains("refuted=1");
    assert_eq!(results(&work)?[1], result("162016", "", "0", "no_match"));
    Ok(())
}

/// The workbook of one run is the list of the next: an Excel file, whose second sheet has the hotels.
#[laravel::test(app = create)]
async fn a_list_can_be_a_sheet_of_a_workbook(app: Application) -> laravel::Result<()> {
    our_hotels().await?;
    let folder = supplier(usual_columns())?;
    app.command(&command(&folder, "")).await.assert_successful();
    let first = results(&folder.path().join("work"))?;

    let settings = json!({
        "supplier": "acme",
        "input": {
            "path": folder.path().join("work/acme-mapping.xlsx"),
            "sheet": 2,
            "columns": {"external_id": 0, "name": "supplier_name", "lat": "lat", "lon": "lon"},
        },
        "countries": ["TR"],
    });
    fs::write(folder.path().join("acme.json"), settings.to_string())?;
    let again = folder.path().join("again");
    let options = format!("--work {}", again.display());
    app.command(&command(&folder, &options)).await.assert_successful();
    // Only the hotel without a position has lost something, which is its town.
    assert_eq!(results(&again)?[..2], first[..2]);
    Ok(())
}

#[laravel::test(app = create)]
async fn a_mistake_is_told_before_anything_is_written(app: Application) -> laravel::Result<()> {
    let folder = supplier(json!({"name": "hotel"}))?;
    app.command(&command(&folder, "--stage sort"))
        .await
        .assert_failed()
        .assert_error_output_contains("unknown variant `sort`");
    app.command(&command(&folder, "--stage combine"))
        .await
        .assert_failed()
        .assert_error_output_contains("03_candidates.json is not there yet");
    app.command(&command(&folder, "--stage normalize"))
        .await
        .assert_failed()
        .assert_error_output_contains("list.csv: no column, or more than one, is called \"hotel\"");

    let folder = supplier(usual_columns())?;
    app.command(&command(&folder, "--stage normalize"))
        .await
        .assert_failed()
        .assert_error_output_contains("we have no hotels in TR");
    Ok(())
}
