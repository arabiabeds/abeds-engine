//! The reports and the files of made-up agencies, compared with those of the Go service: see
//! `parity/goldens/retail_reports`. Needs the clone `abeds_catalogue`: see `parity/goldens/catalogue`.

mod desk;
#[path = "../crates/search/tests/golden/mod.rs"]
#[allow(dead_code)]
mod golden;
#[path = "../crates/search/tests/made_up/mod.rs"]
mod made_up;

use std::io::Cursor;

use calamine::{Data, Reader as _, Xlsx};
use desk::{clean, comparable, difference, run};
use laravel::testing::prelude::*;
use serde::Deserialize;
use serde_json::json;

fn on_the_clone() -> Application {
    desk::app_at("2026-12-25T12:00:00Z")
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Line {
    /// SQL that runs before the requests that follow.
    Setup(Vec<String>),
    Step(Step),
}

#[derive(Deserialize)]
struct Step {
    user: i64,
    request: String,
    status: u16,
    r#type: String,
    #[serde(default)]
    disposition: String,
    #[serde(default)]
    answer: String,
    /// Those of a workbook. The empty ones at the end of a row are not always there.
    #[serde(default)]
    cells: Vec<Vec<String>>,
}

#[laravel::test(app = on_the_clone)]
async fn accountants_read_what_the_go_service_tells_them(app: Application) -> laravel::Result<()> {
    clean().await?;
    desk::script(include_str!("../parity/goldens/retail_cancel/agencies.sql")).await?;
    desk::open(&app).await?;

    let (mut found, mut count) = (Vec::new(), 0);
    for line in desk::lines::<Line>("retail_reports/reports.jsonl.gz") {
        let step = match line {
            Line::Setup(statements) => {
                for sql in &statements {
                    run(sql).await?;
                }
                continue;
            }
            Line::Step(step) => step,
        };
        count += 1;
        let response = desk::request(&app, step.user, "GET", &step.request).await.await;
        let header = |name: &str| response.header(name).unwrap_or_default().to_owned();
        let mut problems = golden::differences(
            &json!([step.status, step.r#type, step.disposition]),
            &json!([
                response.status().as_u16(),
                header("content-type"),
                header("content-disposition")
            ]),
        );
        if step.cells.is_empty() {
            let (ours, theirs) = (comparable(&response.text()), comparable(&step.answer));
            if ours != theirs {
                problems.push(difference("answer", &ours, &theirs));
            }
        } else {
            problems.extend(golden::differences(
                &json!(trimmed(step.cells)),
                &json!(trimmed(cells(response.bytes().to_vec()))),
            ));
        }
        let label = format!("user {}: {}", step.user, step.request);
        found.extend(problems.into_iter().map(|problem| format!("{label}\n{problem}")));
        if golden::is_enough(&found) {
            break;
        }
    }

    clean().await?;
    golden::assert_none(&found);
    assert!(count > 400, "only {count} answers were compared");
    Ok(())
}

/// The cells of the only sheet.
fn cells(workbook: Vec<u8>) -> Vec<Vec<String>> {
    let mut workbook: Xlsx<_> = calamine::open_workbook_from_rs(Cursor::new(workbook)).unwrap();
    let sheet = workbook.worksheet_range_at(0).unwrap().unwrap();
    let rows = sheet.rows().map(|row| {
        let cells = row.iter().map(|cell| match cell {
            Data::Empty => String::new(),
            Data::Float(number) => number.to_string(),
            Data::String(text) => text.clone(),
            other => panic!("a cell is neither a text nor a number: {other:?}"),
        });
        cells.collect()
    });
    rows.collect()
}

fn trimmed(mut rows: Vec<Vec<String>>) -> Vec<Vec<String>> {
    for row in &mut rows {
        let filled = row.iter().rposition(|cell| !cell.is_empty());
        row.truncate(filled.map_or(0, |last| last + 1));
    }
    rows
}
