//! The work that no request carries, compared with what the Go service asks its suppliers and leaves in the
//! tables: see `parity/goldens/follow_up`. Needs the clone `abeds_catalogue`: see `parity/goldens/catalogue`.

#[allow(dead_code, reason = "the other tests of bookings need more of it")]
mod counter;
#[path = "../../search/tests/golden/mod.rs"]
mod golden;
#[path = "../../search/tests/made_up/mod.rs"]
mod made_up;
#[allow(dead_code, reason = "the tests of the search need more of it")]
mod shop;

use std::sync::LazyLock;

use counter::masks::{Masks, session_so_far};
use counter::{Server, TURN, header, regex, run};
use laravel::{Application, Result, db};
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};

const ROWS: &str = include_str!("../../../parity/goldens/follow_up/rows.sql");
const CLEAN: &str = include_str!("../../../parity/goldens/follow_up/clean.sql");

const NO_ANSWER: &str = "an internal error occurred; check the server logs for details";
static NO_ROOM: LazyLock<Regex> =
    LazyLock::new(|| regex(r"itinerary <\w+ \d+> has no active room that can be cancelled"));

/// Some rows and the passes over them.
#[derive(Deserialize)]
struct Story {
    /// Whether a change that costs the client money is refused.
    #[serde(default)]
    guarded: bool,
    setup: Vec<String>,
    steps: Vec<Step>,
    /// The session that `<session>` stands for, after everything.
    session: Option<Value>,
}

#[derive(Deserialize)]
struct Step {
    #[serde(default)]
    before: Vec<String>,
    /// `open`, or `rest` for the failed creates and the changes.
    r#do: String,
    #[serde(default)]
    asked: Value,
    rows: Value,
}

async fn clean() -> Result<()> {
    for sql in CLEAN.split(";\n").filter(|sql| !sql.trim().is_empty()) {
        run(sql).await?;
    }
    Ok(())
}

async fn rows() -> Result<Value> {
    let rows: Option<String> = db::default_connection()?.query(ROWS).scalar().await?;
    Ok(serde_json::from_str(&rows.unwrap()).unwrap())
}

/// Go has no answer for a cancelled booking with a room that is not, where we say so.
fn forget_answer(go: &Value, rust: &mut Value) {
    let text = rust.to_string();
    if go.to_string().contains(NO_ANSWER) {
        *rust = serde_json::from_str(&NO_ROOM.replace_all(&text, NO_ANSWER)).unwrap();
    }
}

/// Everything asked in one pass. Several attempts are looked up at the same time, so the order says nothing.
fn sorted(asked: Value) -> Value {
    let Value::Array(mut asked) = asked else {
        return json!([]);
    };
    asked.sort_by_cached_key(|asked| ["key", "id", "state", "what"].map(|name| asked[name].to_string()));
    Value::Array(asked)
}

#[laravel::test(app = made_up::app)]
async fn what_nobody_finished_ends_as_at_the_go_service(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let mut server = Server::open(&app, made_up::clock).await?;
    let mut is_guarded = false;
    let mut found = Vec::new();
    for (at, story) in golden::lines::<Story>("../follow_up/follow_ups.jsonl.gz")
        .iter()
        .enumerate()
    {
        if story.guarded != is_guarded {
            is_guarded = story.guarded;
            let switch = |bookings: &mut abeds_booking::BookingService| bookings.guards_changes = is_guarded;
            server = Server::open_with(&app, made_up::clock, switch).await?;
        }
        clean().await?;
        let mut session = String::new();
        if story.session.is_some() {
            let (_, headers, _) = server
                .ask(
                    "POST",
                    "/client/v1/bookings",
                    "key-free",
                    r#"{"prebook_token": "unknown"}"#.to_owned(),
                )
                .await;
            session = header(&headers, "x-abeds-session");
            server.shop.ended(&session).await?;
        }
        for sql in &story.setup {
            run(&sql.replace("<session>", &session)).await?;
        }
        let (mut go_masks, mut masks) = (Masks::default(), Masks::default());
        for (n, step) in story.steps.iter().enumerate() {
            for sql in &step.before {
                run(sql).await?;
            }
            made_up::quote::ASKED.lock().unwrap().clear();
            if step.r#do == "open" {
                server.bookings.follow_up_open(Some(&server.shop.log)).await?;
            } else {
                server.bookings.follow_up_failed().await?;
                server.bookings.settle_changes().await?;
            }
            let asked = std::mem::take(&mut *made_up::quote::ASKED.lock().unwrap());
            let mut differences = golden::differences(&sorted(step.asked.clone()), &sorted(json!(asked)));
            let (go, mut rust) = (go_masks.value(&step.rows), masks.value(&rows().await?));
            forget_answer(&go, &mut rust);
            differences.extend(golden::differences(&go, &rust));
            let is_broken = !differences.is_empty();
            let label = |difference| format!("story {at} step {n} {}: {difference}", step.r#do);
            found.extend(differences.into_iter().map(label));
            if is_broken {
                break;
            }
        }
        if let Some(go) = &story.session {
            let rust = session_so_far(&server, &session, false).await?;
            let rust = json!({
                "kind": rust["kind"], "status": rust["status"], "steps": rust["steps"],
                "itinerary_id": rust["itinerary_id"], "links": rust["links"], "notes": rust["notes"],
            });
            let differences = golden::differences(go, &rust);
            found.extend(
                differences
                    .into_iter()
                    .map(|difference| format!("story {at} session: {difference}")),
            );
        }
        if golden::is_enough(&found) {
            break;
        }
    }
    clean().await?;
    golden::assert_none(&found);
    Ok(())
}
