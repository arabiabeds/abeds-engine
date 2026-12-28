//! Creates over REST and gRPC, compared with what the Go service answers, asks its suppliers and leaves
//! in the tables: see `parity/goldens/create`. Needs the clone `abeds_catalogue`: see
//! `parity/goldens/catalogue`.
//!
//! Go recorded ids, keys and moments as they were. [`Masks`] replaces them on both sides.

#[allow(dead_code, reason = "the other tests of bookings need more of it")]
mod counter;
#[path = "../../search/tests/golden/mod.rs"]
mod golden;
#[path = "../../search/tests/made_up/mod.rs"]
mod made_up;
#[allow(dead_code, reason = "the tests of the search need more of it")]
mod shop;

use std::collections::HashMap;

use abeds_booking::CreateRequest;
use abeds_partner_api::pb;
use counter::masks::{Masks, forget_boards, long_session, with, without};
use counter::{Names, Server, TURN, clean, header, own_words};
use laravel::db;
use laravel::{Application, Result};
use prost::Message as _;
use serde::Deserialize;
use serde_json::{Map, Value, json};

const ROWS: &str = include_str!("../../../parity/goldens/create/rows.sql");
const QUOTE: &str = "/client/v1/bookings/quote";

/// A search and the bookings of what it found, by one key that has no other booking.
#[derive(Deserialize)]
struct Case {
    key: String,
    #[serde(default)]
    target: String,
    #[serde(default)]
    search: String,
    steps: Vec<Step>,
    sessions: Value,
}

/// A quote or a create. The token of the nth quote is written as `<token n>`.
#[derive(Deserialize)]
struct Step {
    /// SQL that runs first.
    #[serde(default)]
    before: Vec<String>,
    /// A path, or `grpc`.
    target: String,
    request: String,
    status: i64,
    #[serde(default)]
    headers: HashMap<String, String>,
    session: usize,
    body: String,
    /// The names of the offers in a message, by their ids.
    #[serde(default)]
    names: HashMap<String, String>,
    #[serde(default)]
    message: String,
    #[serde(default)]
    asked: Value,
    #[serde(default)]
    rows: Value,
    #[serde(default)]
    references: Vec<String>,
}

/// Every row that the creates of the key left, and what the references of its lines contain.
async fn kept(server: &Server, key: &str) -> Result<(Value, Vec<String>)> {
    let row = db::default_connection()?.query(ROWS).bind(key);
    let (rows, references): (String, String) = row.select_one_as().await?.unwrap();
    let sealed = references.split(',').filter(|sealed| !sealed.is_empty());
    let open = |sealed| Ok(String::from_utf8(server.sealer.open(&hex::decode(sealed).unwrap())?)?);
    let references = sealed.map(open).collect::<Result<_>>()?;
    Ok((serde_json::from_str(&rows)?, references))
}

fn message(asked: CreateRequest) -> pb::CreateBookingRequest {
    let guest = asked.guest;
    pb::CreateBookingRequest {
        property_id: asked.property_id,
        room_id: asked.room_id,
        rate_id: asked.rate_id,
        checkin: asked.checkin,
        checkout: asked.checkout,
        occupancy: asked.occupancy as i32,
        currency: asked.currency,
        hold_token: asked.hold_token,
        prebook_token: asked.prebook_token,
        guest: Some(pb::Guest {
            first_name: guest.first_name,
            last_name: guest.last_name,
            email: guest.email,
            phone: guest.phone,
            title: guest.title,
            birth_date: guest.birth_date,
        }),
        special_instructions: asked.special_instructions,
        rooms: asked
            .rooms
            .into_iter()
            .map(|room| pb::RoomGuests {
                room_index: room.room_index as i32,
                guests: room
                    .guests
                    .into_iter()
                    .map(|guest| pb::RoomGuest {
                        first_name: guest.first_name,
                        last_name: guest.last_name,
                        title: guest.title,
                        birth_date: guest.birth_date,
                    })
                    .collect(),
            })
            .collect(),
        client_reference: asked.client_reference,
    }
}

/// What came back for a step: the status, the headers and the body, which is a message as JSON over gRPC.
struct Answer {
    status: i64,
    replay: String,
    retry_after: String,
    session: String,
    body: String,
    message: String,
}

async fn send(server: &Server, step: &Step, key: &str, request: String) -> Result<Answer> {
    if step.target != "grpc" {
        let (status, headers, body) = server.post(&step.target, key, request).await;
        return Ok(Answer {
            status: status.into(),
            replay: header(&headers, "idempotent-replay"),
            retry_after: header(&headers, "retry-after"),
            session: header(&headers, "x-abeds-session"),
            body,
            message: String::new(),
        });
    }
    let mut fields: Map<String, Value> = serde_json::from_str(&request)?;
    fields.retain(|_, value| !value.is_null());
    let mut call = tonic::Request::new(message(serde_json::from_value(fields.into())?));
    call.metadata_mut()
        .insert("authorization", shop::signed(key).parse().unwrap());
    let (code, text, metadata, body) = match server.calls().create(call).await {
        Ok(answer) => {
            let metadata = answer.metadata().clone();
            (0, String::new(), metadata, json!(answer.into_inner()).to_string())
        }
        Err(refusal) => {
            let code: i32 = refusal.code().into();
            (
                code,
                refusal.message().to_owned(),
                refusal.metadata().clone(),
                String::new(),
            )
        }
    };
    let metadata = metadata.into_headers();
    Ok(Answer {
        status: code.into(),
        replay: header(&metadata, "idempotent-replay"),
        retry_after: String::new(),
        session: header(&metadata, "x-abeds-session"),
        body,
        message: text,
    })
}

fn app() -> Application {
    made_up::app_at(include_str!("../../../parity/goldens/create/recorded_at"))
}

#[laravel::test(app = app)]
async fn partners_book_what_they_book_at_the_go_service(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    clean().await?;

    let mut names = Names::default();
    let mut found = Vec::new();
    for (at, case) in golden::lines::<Case>("../create/creates.jsonl.gz").iter().enumerate() {
        let key = case.key.as_str();
        let (mut go_masks, mut masks) = (Masks::default(), Masks::default());
        let mut tokens = Vec::<String>::new();
        // The sessions of the case, with the number of their steps.
        let mut sessions = Vec::<(String, i64)>::new();
        if !case.search.is_empty() {
            let (_, id, answer) = server.send(&case.target, key, case.search.clone()).await;
            names.learn(&server.shop, key, &answer);
            server.shop.ended(&id).await?;
            sessions.push((id, 1));
        }
        for (n, step) in case.steps.iter().enumerate() {
            for sql in &step.before {
                let sql = with(&tokens, sql);
                db::default_connection()?.query(db::AssertSqlSafe(sql)).update().await?;
            }
            made_up::quote::ASKED.lock().unwrap().clear();
            let request = with(&tokens, &names.resolve(key, &step.request));
            let answer = send(&server, step, key, request).await?;
            let asked = std::mem::take(&mut *made_up::quote::ASKED.lock().unwrap());
            let place = sessions
                .iter()
                .position(|(id, _)| *id == answer.session)
                .unwrap_or_else(|| {
                    sessions.push((answer.session.clone(), 0));
                    sessions.len() - 1
                });
            let (id, steps) = &mut sessions[place];
            *steps += 1;
            if !id.is_empty() {
                // A request that comes earlier gets the number of the step before it.
                server.shop.ended_after(id, *steps).await?;
            }
            let mut differences =
                golden::differences(&json!([step.status, step.session]), &json!([answer.status, place]));

            let shown = without(&tokens, &names.named(key, &step.request, &answer.body));
            if step.target == QUOTE {
                // Quotes have a test of their own.
                let answer: Value = serde_json::from_str(&answer.body)?;
                if let Some(token) = answer["prebook_token"].as_str() {
                    tokens.push(token.to_owned());
                }
            } else {
                let go = |name| step.headers.get(name).cloned().unwrap_or_default();
                differences.extend(golden::differences(
                    &json!([go("idempotent-replay"), go("retry-after"), step.message]),
                    &json!([answer.replay, answer.retry_after, answer.message]),
                ));
                let body = if step.target == "grpc" && step.status == 0 {
                    let mut message = pb::CreateBookingResponse::decode(&*hex::decode(&step.body).unwrap()).unwrap();
                    // Go shows the supplier's own rate id over gRPC and hides it over REST. We hide it.
                    message.booking.as_mut().unwrap().rate_plan_id.clear();
                    let ids = step.names.iter();
                    ids.fold(json!(message).to_string(), |text, (id, name)| text.replace(id, name))
                } else {
                    step.body.clone()
                };
                let (go, rust) = (go_masks.apply(own_words(&body)), masks.apply(own_words(&shown)));
                if go != rust {
                    let parsed = |text: &str| serde_json::from_str(text).unwrap_or(Value::from(text));
                    let (parsed_go, mut parsed_rust) = (parsed(&go), parsed(&rust));
                    let is_known = forget_boards(&parsed_go, &mut parsed_rust);
                    differences.extend(golden::differences(&parsed_go, &parsed_rust));
                    if !is_known {
                        differences.push(format!("the bytes differ: go {go}, rust {rust}"));
                    }
                }
                differences.extend(golden::differences(&step.asked, &json!(asked)));
                let (rows, references) = kept(&server, key).await?;
                let rows = without(&tokens, &names.named(key, "", &rows.to_string()));
                let rows: Value = serde_json::from_str(&rows)?;
                let (go, mut rust) = (go_masks.value(&step.rows), masks.value(&rows));
                forget_boards(&go, &mut rust);
                differences.extend(golden::differences(&go, &rust));
                differences.extend(golden::differences(&json!(step.references), &json!(references)));
            }
            let label = |difference| {
                format!(
                    "case {at} step {n} {key} {} {}: {difference}",
                    step.target, step.request
                )
            };
            let is_broken = !differences.is_empty();
            found.extend(differences.into_iter().map(label));
            if is_broken {
                break;
            }
        }
        for (n, go) in case
            .sessions
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .take(sessions.len())
        {
            let mut rust = long_session(&server, &sessions[n].0, n > 0).await?;
            // The recorder of creates does not look at it.
            rust.as_object_mut().map(|session| session.remove("summary"));
            let differences = golden::differences(&go_masks.value(go), &masks.value(&rust));
            found.extend(
                differences
                    .into_iter()
                    .map(|difference| format!("case {at} {key} session {n}: {difference}")),
            );
        }
        clean().await?;
        if golden::is_enough(&found) {
            break;
        }
    }
    golden::assert_none(&found);
    Ok(())
}
