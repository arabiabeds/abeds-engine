//! Quotes over REST and gRPC, compared with what the Go service sends, asks its suppliers and stores:
//! see `parity/goldens/quote`. Needs the clone `abeds_catalogue`: see `parity/goldens/catalogue`.

#[allow(dead_code, reason = "the other tests of bookings need more of it")]
mod counter;
#[path = "../../search/tests/golden/mod.rs"]
mod golden;
#[path = "../../search/tests/made_up/mod.rs"]
mod made_up;
#[allow(dead_code, reason = "the tests of the search need more of it")]
mod shop;

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use abeds_db::supplier_access::{self, AccountBinding, ClientRule, Subject};
use abeds_foundation::seal::Sealer;
use abeds_partner_api::pb;
use abeds_search::access::AccessRules;
use abeds_search::{Connections, Setup};
use counter::{MILLIS, Names, Server, TOKEN, TURN, clean, own_words, regex};
use jiff::Timestamp;
use laravel::db;
use laravel::{Application, Result};
use made_up::MadeUp;
use prost::Message as _;
use regex::{Captures, Regex};
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// A search and the quotes of what it found. An id of an offer is written as `<the supplier's rate id>`,
/// with `+n` for another bed and the owner before a `/` when it is from an earlier search.
#[derive(Deserialize)]
struct Case {
    key: String,
    #[serde(default)]
    target: String,
    #[serde(default)]
    search: String,
    quotes: Vec<Step>,
}

#[derive(Deserialize)]
struct Step {
    target: String,
    key: String,
    request: String,
    status: u16,
    continues: bool,
    body: String,
    #[serde(default)]
    asked: Value,
    #[serde(default)]
    hold: Value,
    #[serde(default)]
    attempts: Value,
    grpc: Option<Call>,
}

#[derive(Deserialize)]
struct Call {
    code: i32,
    message: String,
    #[serde(default)]
    answer: String,
}

static TEST_TOKEN: LazyLock<Regex> = LazyLock::new(|| regex(r#""TEST-HOLD-([0-9A-F]+)""#));
static EXPIRY: LazyLock<Regex> = LazyLock::new(|| regex(r#""expires_at":"([^"]*)""#));

fn minutes_left(expires_at: Timestamp) -> String {
    let left = expires_at.duration_since(shop::clock());
    format!("in {} minutes", left.as_secs() / 60)
}

/// What the quote with this token left in the tables. It is taken out again.
async fn kept(sealer: &Sealer, token: &str) -> Result<(Value, Value)> {
    let row: Option<(i64, String, Vec<u8>, Timestamp, String)> = db::query!(
        "SELECT h.id,
                (to_jsonb(h) - ARRAY['id', 'token_hash', 'created_at', 'expires_at', 'supplier_context'])::text,
                h.supplier_context, h.expires_at,
                (SELECT jsonb_agg(to_jsonb(a) - ARRAY['id', 'hold_id', 'created_at'])::text
                 FROM own_portal.commerce_attempts a WHERE a.hold_id = h.id)
         FROM own_portal.live_offer_holds h WHERE h.token_hash = sha256(convert_to({token}, 'UTF8'))"
    )
    .select_one_as()
    .await?;
    let (id, hold, sealed, expires_at, attempts) = row.expect("a quote stores what its token stands for");
    db::query!("DELETE FROM own_portal.commerce_attempts WHERE hold_id = {id}")
        .delete()
        .await?;
    db::query!("DELETE FROM own_portal.live_offer_holds WHERE id = {id}")
        .delete()
        .await?;
    let mut hold: Value = serde_json::from_str(&hold)?;
    hold["supplier_context"] = String::from_utf8(sealer.open(&sealed)?)?.into();
    hold["expires_at"] = minutes_left(expires_at).into();
    Ok((hold, serde_json::from_str(&attempts.replace(token, "<token>"))?))
}

#[laravel::test(app = made_up::app)]
async fn partners_get_the_quotes_of_the_go_service(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, shop::clock).await?;
    let mut client = server.calls();
    let Server { shop, sealer, .. } = &server;

    let mut names = Names::default();
    let mut found = Vec::new();
    for case in golden::lines::<Case>("../quote/quotes.jsonl.gz") {
        let mut searched = String::new();
        if !case.search.is_empty() {
            let (_, session, answer) = server.send(&case.target, &case.key, case.search.clone()).await;
            names.learn(shop, &case.key, &answer);
            shop.ended(&session).await?;
            searched = session;
        }
        for step in &case.quotes {
            let key = &step.key;
            let request = names.resolve(key, &step.request);
            made_up::quote::ASKED.lock().unwrap().clear();
            let (status, session, answer) = server.send(&step.target, key, request.clone()).await;
            let asked = std::mem::take(&mut *made_up::quote::ASKED.lock().unwrap());

            let mut stored = (Value::Null, Value::Null);
            if let Some(token) = TOKEN.captures(&answer) {
                let (mut hold, attempts) = kept(sealer, &token[1]).await?;
                if hold["session_id"] == session {
                    hold["session_id"] = "<session>".into();
                }
                let hold = names.named(key, &step.request, &hold.to_string());
                stored = (serde_json::from_str(&hold)?, attempts);
            }
            let answer = TOKEN.replace_all(&answer, r#""<token>""#);
            let answer = TEST_TOKEN.replace_all(&answer, |token: &Captures| {
                format!(r#""TEST-HOLD-<{}>""#, token[1].len())
            });
            let answer = EXPIRY.replace_all(&answer, |at: &Captures| {
                format!(r#""expires_at":"{}""#, minutes_left(at[1].parse().unwrap()))
            });
            let answer = MILLIS.replace_all(&answer, r#""$1":0"#);
            let answer = names.named(key, &step.request, &answer);

            let head = json!([status, !session.is_empty() && session == searched]);
            let mut differences = golden::differences(&json!([step.status, step.continues]), &head);
            differences.extend(golden::differences(&step.asked, &json!(asked)));
            differences.extend(golden::differences(&step.hold, &stored.0));
            differences.extend(golden::differences(&step.attempts, &stored.1));
            if own_words(&step.body) != own_words(&answer) {
                let parsed = |text: &str| serde_json::from_str(text).unwrap_or(Value::from(text));
                differences.extend(golden::differences(&parsed(&step.body), &parsed(&answer)));
                differences.push(format!("the bytes differ: go {}, rust {answer}", step.body));
            }

            if let Some(call) = &step.grpc {
                let mut fields: Map<String, Value> = serde_json::from_str(&request)?;
                fields.retain(|_, value| !value.is_null());
                let asked: Asked = serde_json::from_value(fields.into())?;
                let mut message = tonic::Request::new(asked.into());
                let metadata = message.metadata_mut();
                metadata.insert("authorization", shop::signed(key).parse().unwrap());
                let (code, text, answer) = match client.quote(message).await {
                    Ok(answer) => (0, String::new(), Some(answer.into_inner())),
                    Err(refusal) => (refusal.code().into(), refusal.message().to_owned(), None),
                };
                let text = names.named(key, &step.request, &text);
                differences.extend(golden::differences(
                    &json!([call.code, call.message]),
                    &json!([code, text]),
                ));
                let go = pb::QuoteResponse::decode(&*hex::decode(&call.answer).unwrap()).unwrap();
                let rust = match answer {
                    Some(answer) => comparable(sealer, answer).await?,
                    None => pb::QuoteResponse::default(),
                };
                let rust = names.named(key, &step.request, &json!(rust).to_string());
                let rust: Value = serde_json::from_str(&rust)?;
                differences.extend(golden::differences(&json!(go), &rust));
            }
            let label = |difference| format!("{key} {}: {difference}", step.request);
            found.extend(differences.into_iter().map(label));
        }
        if golden::is_enough(&found) {
            break;
        }
    }
    golden::assert_none(&found);
    Ok(())
}

/// A client may repeat the stay it searched, and it must be the stay of the offer.
#[laravel::test(app = made_up::app)]
async fn the_stay_of_a_rate_can_be_repeated(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, shop::clock).await?;
    let key = "key-free";
    let rate_id = server.rate(key, "expedia").await;
    let quote = async |stay: Value| {
        let mut request = json!({"rate_id": rate_id});
        request
            .as_object_mut()
            .unwrap()
            .extend(stay.as_object().unwrap().clone());
        let (status, _, answer) = server.send("/client/v1/bookings/quote", key, request.to_string()).await;
        let answer: Value = serde_json::from_str(&answer).unwrap();
        (status, answer["error"]["field"].clone(), answer["total_amount"].clone())
    };

    let without = quote(json!({})).await;
    let with_spaces = quote(json!({"checkin": " 2027-06-01 ", "checkout": "2027-06-03 ", "room_id": "  "})).await;
    assert_eq!(with_spaces, without);
    assert_eq!(without.1, Value::Null);

    // The first difference is named, in the order of the documentation.
    let of_another = quote(json!({"checkin": "2027-06-02", "room_id": "another", "occupancy": 7})).await;
    assert_eq!(of_another, (409, "room_id".into(), Value::Null));

    clean().await
}

/// What was sold when a client searched may be closed to it by the time it quotes.
#[laravel::test(app = made_up::app)]
async fn a_rate_can_be_closed_after_the_search(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, shop::clock).await?;
    let change = |change: &dyn Fn(&mut Setup)| server.shop.service.change(change);
    let key = "key-free";
    let rate_id = server.rate(key, "expedia").await;
    let live = server.shop.service.offer(key, &rate_id, Timestamp::MIN).unwrap();
    let account = live.seller.account_id.expect("the key has an account of its own");
    let seller = |account| {
        let rooms = Arc::default();
        Arc::new(MadeUp {
            code: "expedia",
            account,
            is_by_room: false,
            delay: Duration::ZERO,
            rooms,
        })
    };
    let before = server.shop.service.setup();

    // An account that is switched off sells nothing, and the main one does not step in.
    let mut connections = Connections::default();
    connections.insert_main(1, seller(0));
    connections.insert_account(account, 1, false, seller(account));
    let connections = Arc::new(connections);
    let mut rules = supplier_access::load().await?;
    let test_key = "key-test";
    rules.accounts.push(AccountBinding {
        subject: Subject::Client {
            api_key: test_key.to_owned(),
        },
        supplier_code: "expedia".to_owned(),
        account_id: account,
    });
    let access = Some(Arc::new(AccessRules::new(&rules)));
    change(&|setup| setup.access = access.clone());
    let test_rate_id = server.rate(test_key, "expedia").await;
    change(&|setup| setup.connections = connections.clone());
    let changed = "the selected offer changed; request a new quote";
    assert_eq!(server.quote(key, &rate_id).await, (409, changed.into()));
    // A test credential asks no supplier, and hears the same.
    assert_eq!(server.quote(test_key, &test_rate_id).await, (409, changed.into()));
    change(&|setup| {
        setup.connections = before.connections.clone();
        setup.access = before.access.clone();
    });

    // The rules no longer let the client have this supplier.
    let mut rules = supplier_access::load().await?;
    rules.clients.retain(|rule| rule.api_key != key);
    rules.clients.push(ClientRule {
        api_key: key.to_owned(),
        supplier_codes: vec!["juniper".to_owned()],
    });
    let access = Some(Arc::new(AccessRules::new(&rules)));
    change(&|setup| setup.access = access.clone());
    let (status, message) = server.quote(key, &rate_id).await;
    assert_eq!(status, 404);
    assert!(message.as_str().unwrap().contains("is unknown or has expired"));
    change(&|setup| setup.access = before.access.clone());

    // An account that the database knows as another supplier's: what it confirmed cannot be booked.
    let of_another = db::query!(
        "SELECT a.id FROM own_portal.supplier_accounts a JOIN own_portal.suppliers s ON s.id = a.supplier_id
         WHERE s.code = 'iol' LIMIT 1"
    );
    let of_another = of_another.scalar::<i64>().await?.unwrap();
    let mut rules = supplier_access::load().await?;
    for binding in &mut rules.accounts {
        if binding.supplier_code == "expedia" {
            binding.account_id = of_another;
        }
    }
    let access = Some(Arc::new(AccessRules::new(&rules)));
    let mut connections = Connections::default();
    connections.insert_account(of_another, 1, true, seller(of_another));
    let connections = Arc::new(connections);
    change(&|setup| {
        setup.access = access.clone();
        setup.connections = connections.clone();
    });
    let rate_id = server.rate(key, "expedia").await;
    let (status, message) = server.quote(key, &rate_id).await;
    assert_eq!(
        (status, message.as_str().unwrap()),
        (500, "an internal error occurred; check the server logs for details")
    );
    let stored =
        db::query!("SELECT count(*) FROM own_portal.live_offer_holds WHERE supplier_account_id = {of_another}");
    assert_eq!(stored.scalar::<i64>().await?, Some(0));
    Ok(())
}

/// A gRPC request, read from the body of the REST request with the same names.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Asked {
    offer_id: String,
    property_id: String,
    room_id: String,
    rate_id: String,
    rate_ids: Vec<String>,
    checkin: String,
    checkout: String,
    /// The recorder's reader also takes a number that is written as a text.
    occupancy: Value,
    currency: String,
}

impl From<Asked> for pb::QuoteRequest {
    fn from(asked: Asked) -> Self {
        Self {
            offer_id: asked.offer_id,
            property_id: asked.property_id,
            room_id: asked.room_id,
            rate_id: asked.rate_id,
            rate_ids: asked.rate_ids,
            checkin: asked.checkin,
            checkout: asked.checkout,
            occupancy: match asked.occupancy {
                Value::String(text) => text.parse().unwrap(),
                number => number.as_i64().unwrap_or_default() as i32,
            },
            currency: asked.currency,
        }
    }
}

/// The answer without what differs each time. What it stored is taken out again.
async fn comparable(sealer: &Sealer, answer: pb::QuoteResponse) -> Result<pb::QuoteResponse> {
    assert_eq!(answer.hold_token, answer.prebook_token);
    if !answer.hold_token.starts_with("TEST-") {
        kept(sealer, &answer.hold_token).await?;
    }
    Ok(pb::QuoteResponse {
        hold_token: "<token>".to_owned(),
        prebook_token: "<token>".to_owned(),
        expires_at: minutes_left(answer.expires_at.parse()?),
        execution_time_ms: 0,
        ..answer
    })
}
