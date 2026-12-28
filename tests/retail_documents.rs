//! The papers of made-up bookings: every line of text and where it stands, compared with those of the Go service. See
//! `parity/goldens/retail_documents`. Needs the clone `abeds_catalogue`: see `parity/goldens/catalogue`.

mod desk;
#[path = "../crates/search/tests/golden/mod.rs"]
#[allow(dead_code)]
mod golden;
#[path = "../crates/search/tests/made_up/mod.rs"]
mod made_up;

use abeds_retail::{Paper, RetailService};
use laravel::testing::prelude::*;
use serde::Deserialize;

use crate::desk::papers::{self, Drawn};

#[derive(Deserialize)]
struct Case {
    setup: Vec<String>,
    steps: Vec<Step>,
}

#[derive(Deserialize)]
#[serde(default)]
#[derive(Default)]
struct Step {
    user: i64,
    request: String,
    status: u16,
    r#type: String,
    disposition: String,
    answer: String,
    title: String,
    sheets: Vec<Drawn>,
}

fn on_the_clone() -> Application {
    desk::app_at(include_str!("../parity/goldens/retail_documents/recorded_at"))
}

#[laravel::test(app = on_the_clone)]
async fn papers_say_what_those_of_the_go_service_say(app: Application) -> laravel::Result<()> {
    let clean = concat!(
        include_str!("../parity/goldens/retail_documents/clean.sql"),
        include_str!("../parity/goldens/retail_api/clean.sql"),
        include_str!("../parity/goldens/retail_bookings/clean.sql")
    );
    desk::script(clean).await?;
    desk::script(include_str!("../parity/goldens/retail_cancel/agencies.sql")).await?;
    desk::open(&app).await?;
    let service = app.resolve::<RetailService>().await;

    let (mut papers, mut differences) = (0, Vec::new());
    for case in desk::lines::<Case>("retail_documents/documents.jsonl.gz") {
        for sql in &case.setup {
            desk::run(sql).await?;
        }
        for step in &case.steps {
            let (_, target) = step.request.split_once(' ').unwrap();
            let response = desk::request(&app, step.user, "GET", target).await.await;
            let header = |name: &str| response.header(name).unwrap_or_default().to_owned();
            let seen = (
                response.status().as_u16(),
                header("content-type"),
                header("content-disposition"),
            );
            let wanted = (step.status, step.r#type.clone(), step.disposition.clone());
            if seen != wanted {
                differences.push(format!(
                    "  {}\n    ours   {seen:?}\n    theirs {wanted:?}",
                    step.request
                ));
                continue;
            }
            if step.sheets.is_empty() {
                let (ours, theirs) = (desk::comparable(&response.text()), desk::comparable(&step.answer));
                if ours != theirs {
                    differences.push(desk::difference(&step.request, &ours, &theirs));
                }
                continue;
            }
            assert!(response.bytes().starts_with(b"%PDF-"), "{}", step.request);
            papers += 1;
            let paper = paper(&app, &service, step.user, target).await?;
            if let Some(difference) = papers::compare(&paper, &step.title, &step.sheets) {
                differences.push(format!("  {}\n{difference}", step.request));
            }
        }
    }
    desk::script(clean).await?;
    let count = differences.len();
    differences.truncate(12);
    assert!(
        differences.is_empty(),
        "{count} differences:\n{}",
        differences.join("\n")
    );
    assert!(papers > 850, "{papers}");
    Ok(())
}

/// The same paper before it becomes a file.
async fn paper(app: &Application, service: &RetailService, user: i64, target: &str) -> laravel::Result<Paper> {
    let who = desk::principal(app, user).await;
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let language = query
        .split('&')
        .find_map(|part| part.strip_prefix("lang="))
        .unwrap_or_default();
    let mut parts = path.rsplit('/');
    let kind = parts.next().unwrap();
    let id = parts.next().unwrap();
    if path.contains("/api-bookings/") {
        return Ok(service.api_voucher(&who, id, language, false).await?.paper);
    }
    let id = id.parse().unwrap();
    let document = if kind == "voucher" {
        let with_price = query.split('&').any(|part| part == "price=1");
        service.voucher(&who, id, language, with_price).await?
    } else {
        service.proforma(&who, id, language).await?
    };
    Ok(document.paper)
}
