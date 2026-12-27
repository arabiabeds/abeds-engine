//! What the Go service answered to the same credentials. See `parity/goldens/auth`.

use std::collections::HashMap;
use std::fs::File;
use std::path::Path;

use abeds_auth::client::{ClientRecord, Modules};
use abeds_auth::portal::{PortalPrincipal, Role, Session, UserRecord};
use abeds_auth::retail::{self, Retail};
use abeds_auth::session::{SessionCookie, SessionKey};
use abeds_auth::{Client, Clients, Module, Refusal, partner, password};
use abeds_foundation::error::ApiError;
use flate2::read::GzDecoder;
use http::HeaderMap;
use jiff::Timestamp;
use serde_json::{Value, json};

fn golden(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../parity/goldens/auth")
        .join(name);
    serde_json::from_reader(GzDecoder::new(File::open(path).unwrap())).unwrap()
}

fn list(value: &Value) -> &[Value] {
    value.as_array().unwrap()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn time(value: &Value) -> Timestamp {
    Timestamp::from_second(value.as_i64().unwrap()).unwrap()
}

fn error_json(error: &ApiError) -> Value {
    serde_json::to_value(error).unwrap()
}

fn clients(raw: &str) -> Vec<Client> {
    ClientRecord::parse_all(raw)
        .unwrap()
        .into_iter()
        .map(|record| record.resolve(&HashMap::new()).unwrap())
        .collect()
}

#[test]
fn a_signed_request_gets_the_same_answer() {
    let golden = golden("signature.json.gz");
    let clients = Clients::new(clients(text(&golden["api_clients"])));
    let now = time(&golden["now"]);
    let accepted = |client: &Client| json!({ "key": client.key, "organization_id": client.organization_id });

    let mut count = [0; 2];
    for case in list(&golden["cases"]) {
        let header = text(&case["header"]);

        let rest = match partner::verify(&clients, header, now) {
            Ok(client) => accepted(&client),
            Err(error) => json!({ "error": error_json(&error) }),
        };
        assert_eq!(rest, case["rest"], "REST {header:?}");

        // gRPC metadata is ASCII; Go and Rust write other characters differently in their messages...
        if !header.is_ascii() {
            continue;
        }
        let grpc = match partner::authenticate_grpc(&clients, header, now) {
            Ok(client) => accepted(&client),
            Err(error) => {
                let mut error = error_json(&error);
                error.as_object_mut().unwrap().entry("details").or_insert(Value::Null);
                json!({ "error": error })
            }
        };
        assert_eq!(grpc, case["grpc"], "gRPC {header:?}");

        for (count, answer) in count.iter_mut().zip([rest, grpc]) {
            *count += usize::from(answer.get("key").is_some());
        }
    }
    assert!(count.iter().all(|count| *count > 10), "too few accepted: {count:?}");
}

#[test]
fn a_request_without_a_signature_is_told_what_to_send() {
    let golden = golden("portal.json.gz");
    let none = Clients::default();
    let answer = |header| match partner::authenticate(&none, header, Timestamp::UNIX_EPOCH) {
        Err(Refusal::Denied(error)) => (401, error.to_body()),
        Err(Refusal::Disabled(error)) => (503, error.to_body()),
        other => panic!("{other:?}"),
    };
    for (header, golden) in [
        (None, &golden["partner_anonymous"]),
        (Some("x"), &golden["partner_disabled"]),
    ] {
        let (status, body) = answer(header);
        assert_eq!(golden["status"], status);
        assert_eq!(text(&golden["body"]).as_bytes(), body);
    }
}

#[test]
fn the_environment_is_read_the_same_way() {
    let golden = golden("config.json.gz");
    let slugs = HashMap::from([("acme".to_owned(), 1)]);

    for case in list(&golden["clients"]) {
        let raw = text(&case["raw"]);
        let parsed = ClientRecord::parse_all(raw);
        assert_eq!(parsed.is_err(), case["refused"], "{raw:?}");
        let clients: Vec<_> = parsed
            .unwrap_or_default()
            .into_iter()
            .map(|record| record.resolve(&slugs))
            .collect();
        let expected = list(&case["clients"]);
        assert_eq!(clients.len(), expected.len(), "{raw:?}");
        for (client, expected) in clients.into_iter().zip(expected) {
            // The Go service reads an organization's name and then uses organization 1 for it...
            let slug = text(&expected["organization_slug"]);
            if !slug.is_empty() && !slugs.contains_key(slug) {
                assert!(client.is_err(), "{raw:?}");
                continue;
            }
            let client = client.unwrap();
            let found = json!({
                "key": client.key,
                "secret": client.secret.expose(),
                "mode": client.mode,
                "name": client.name,
                "modules": client.modules,
                "organization_id": client.organization_id,
                "organization_slug": slug,
            });
            assert_eq!(found, *expected, "{raw:?}");
        }
    }

    for case in list(&golden["users"]) {
        let raw = text(&case["raw"]);
        let parsed = UserRecord::parse_all(raw);
        assert_eq!(parsed.is_err(), case["refused"], "{raw:?}");
        let users: Vec<Value> = parsed
            .unwrap_or_default()
            .iter()
            .map(|user| {
                json!({
                    "username": user.username,
                    "password": user.password.expose(),
                    "role": user.role,
                    "organization": user.organization,
                })
            })
            .collect();
        assert_eq!(json!(users), case["users"], "{raw:?}");
    }

    for case in list(&golden["modules"]) {
        let raw = text(&case["raw"]);
        let parsed = Modules::parse(raw);
        assert_eq!(parsed.is_err(), case["refused"], "{raw:?}");
        assert_eq!(json!(parsed.unwrap_or_default()), case["modules"], "{raw:?}");
    }
}

#[test]
fn a_portal_session_reads_the_same_in_both_services() {
    let golden = golden("sessions.json.gz");
    let key = SessionKey::new(text(&golden["secret"]));
    let now = time(&golden["now"]);
    let session = |case: &Value| Session {
        username: text(&case["username"]).to_owned(),
        expires_at: time(&case["expires"]),
        selected_organization_id: case["organization"].as_i64().filter(|id| *id != 0),
    };

    for case in list(&golden["issued"]) {
        assert_eq!(session(case).seal(&key), case["value"]);
    }

    // The Go half of this golden also refuses users it does not know...
    let known = ["op", "view.er", "ayşe k"];
    for case in list(&golden["read"]) {
        let value = text(&case["value"]);
        let read = Session::open(&key, value)
            .filter(|session| now < session.expires_at && known.contains(&session.username.as_str()));
        let expected = case.get("username").map(|_| session(case));
        assert_eq!(read, expected, "{value:?}");
    }

    for case in list(&golden["cookies"]) {
        let mut headers = HeaderMap::new();
        if !text(&case["proto"]).is_empty() {
            headers.insert("x-forwarded-proto", text(&case["proto"]).parse().unwrap());
        }
        let cookie = SessionCookie {
            name: "abeds_session",
            secure: false,
        };
        let value = session(case).seal(&key);
        assert_eq!(cookie.set(&headers, &value, time(&case["expires"])), case["set"]);
        assert_eq!(cookie.clear(&headers), case["clear"]);
    }
}

#[test]
fn a_retail_session_reads_the_same_in_both_services() {
    let golden = golden("sessions.json.gz");
    let retail = Retail::new(&SessionKey::new(text(&golden["secret"])), false);
    let now = time(&golden["now"]);

    for case in list(&golden["retail_issued"]) {
        let value = retail.seal(case["id"].as_i64().unwrap(), time(&case["expires"]));
        assert_eq!(value, case["value"]);
    }
    for case in list(&golden["retail_read"]) {
        let value = text(&case["value"]);
        assert_eq!(retail.user_id(value, now).unwrap_or(0), case["id"], "{value:?}");
    }
}

#[test]
fn a_stored_password_stays_valid() {
    for case in list(&golden("passwords.json.gz")) {
        let (stored, password) = (text(&case["stored"]), text(&case["password"]));
        assert_eq!(
            password::is_match(stored, password),
            case["match"],
            "{stored} {password:?}"
        );
    }
}

#[test]
fn a_new_password_hash_verifies() {
    let hash = password::hash("correct horse");
    assert!(hash.expose().starts_with("pbkdf2-sha256$210000$"));
    assert!(password::is_match(hash.expose(), "correct horse"));
    assert!(!password::is_match(hash.expose(), "wrong horse"));
}

#[test]
fn each_portal_role_sees_the_same_screens() {
    let golden = golden("portal.json.gz");
    for case in list(&golden["views"]) {
        let me = &case["me"];
        let modules = list(&case["modules"]).iter().map(text).collect::<Vec<_>>().join(",");
        let modules = Modules::parse(&modules).unwrap();
        let user = portal_user(text(&me["role"]), case["organization"].as_i64());
        let found = json!({
            "username": me["username"],
            "role": user.role,
            "can_view_suppliers": user.is_operator(),
            "can_switch_organization": user.can_switch_organization(),
            "screens": user.screens(&modules),
            "can_search_as": user.can_search_as(&modules),
            "selected_organization_id": user.selected_organization_id.unwrap_or(0),
        });
        assert_eq!(found, *me);
    }
}

#[test]
fn a_browser_lands_on_the_same_page_after_signing_in() {
    for case in list(&golden("portal.json.gz")["landings"]) {
        let role = match text(&case["username"]) {
            "op" => "operator",
            "owner" => "platform_owner",
            other => {
                assert_eq!(other, "dev");
                "developer"
            }
        };
        let next = text(&case["next"]);
        // Go escapes a path outside ASCII while it writes the Location header...
        let landing = portal_user(role, None).landing(next).replace('ş', "%c5%9f");
        assert_eq!(landing, case["location"], "{next:?}");
    }
}

#[test]
fn retail_roles_may_do_the_same() {
    let roles: Vec<Value> = retail::Role::ALL
        .iter()
        .map(|role| json!({ "role": role, "permissions": role.permissions() }))
        .collect();
    assert_eq!(json!(roles), golden("retail_roles.json.gz"));
}

#[test]
fn a_client_reaches_only_the_modules_it_has() {
    let clients = clients("a:s:live:n:search|content;b:s:live");
    assert!(clients[0].modules.allow(Module::Search));
    assert!(!clients[0].modules.allow(Module::Booking));
    assert!(clients[1].modules.allow(Module::Booking));
}

fn portal_user(role: &str, selected: Option<i64>) -> PortalPrincipal {
    let role = [Role::Viewer, Role::Operator, Role::PlatformOwner, Role::Developer]
        .into_iter()
        .find(|known| known.as_str() == role)
        .unwrap();
    PortalPrincipal {
        username: "someone".to_owned(),
        role,
        organization_id: (role != Role::PlatformOwner).then_some(1),
        selected_organization_id: selected.filter(|id| *id != 0),
        expires_at: Timestamp::MAX,
    }
}
