//! What the Go service answered to the same credentials. See `parity/goldens/auth`.

use std::collections::HashMap;
use std::fs::File;
use std::path::Path;

use abeds_auth::access_token::{Refused, Signer, from_header};
use abeds_auth::api_clients::ClientRecord;
use abeds_auth::client::Modules;
use abeds_auth::portal::{PortalPrincipal, Role, Session, UserRecord};
use abeds_auth::retail::{self, Retail};
use abeds_auth::session::{SessionCookie, SessionKey};
use abeds_auth::{Client, Clients, Mode, Module, Refusal, Secret, partner, password};
use abeds_foundation::error::ApiError;
use flate2::read::GzDecoder;
use http::HeaderMap;
use jiff::{SignedDuration, Timestamp};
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

fn signer(secret: &str) -> Signer {
    Signer::new(secret.as_bytes(), SignedDuration::from_hours(1)).unwrap()
}

/// Both services take the tokens of each other, and end them in the same second.
#[test]
fn an_access_token_gets_the_same_answer() {
    let golden = golden("tokens.json.gz");
    let signer = signer(text(&golden["secret"]));
    let mut live = Client::new("live-key", "new-secret", Mode::Live);
    live.previous = Some((Secret::new("old-secret"), time(&golden["grace_ends"])));
    let clients = Clients::new([
        live,
        Client::new("test-key", "test-secret", Mode::Test),
        Client::new("li&ve<ş>", "secret", Mode::Live),
    ]);

    let mut outcomes = HashMap::new();
    for case in list(&golden["cases"]) {
        let (token, now) = (text(&case["token"]), time(&case["now"]));
        let outcome = match signer.check(&clients, token, now) {
            Ok(_) => "accepted",
            Err(Refused::Expired) => "expired",
            Err(Refused::Invalid) => "invalid",
        };
        assert_eq!(outcome, case["outcome"], "{token} at {now}");
        *outcomes.entry(outcome).or_insert(0) += 1;
    }
    assert_eq!(outcomes.len(), 3, "{outcomes:?}");

    for case in list(&golden["headers"]) {
        let token = from_header(text(&case["header"]));
        assert_eq!(token.is_some(), case["is_token"], "{case}");
        assert_eq!(token.unwrap_or_default(), case["token"], "{case}");
    }
}

/// A token of ours says what one of the Go service does, in the same words.
#[test]
fn a_new_token_has_the_same_form() {
    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;

    let now = Timestamp::from_second(1_790_000_000).unwrap();
    let signer = signer("a made-up server secret of the tests");
    let secret = Secret::new("live-secret");
    let issued = signer.issue("live-key", &secret, now, None);
    assert_eq!(issued.seconds, 3600);
    let (payload, mac) = issued.token.strip_prefix("abeds_at_").unwrap().split_once('.').unwrap();
    assert_eq!(mac.len(), 43);
    let payload = String::from_utf8(URL_SAFE_NO_PAD.decode(payload).unwrap()).unwrap();
    let id = payload.strip_prefix(r#"{"v":1,"key":"live-key","iat":1790000000,"exp":1790003600,"jti":""#);
    let id = id
        .and_then(|rest| rest.strip_suffix(r#""}"#))
        .unwrap_or_else(|| panic!("{payload}"));
    assert!(
        id.len() == 16 && id.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "{id}"
    );
    assert_ne!(issued, signer.issue("live-key", &secret, now, None));

    // The secret before the last change gives no token that outlives it.
    let after = |minutes| Some(now + SignedDuration::from_mins(minutes));
    assert_eq!(signer.issue("live-key", &secret, now, after(10)).seconds, 600);
    assert_eq!(signer.issue("live-key", &secret, now, after(90)).seconds, 3600);
}

#[test]
fn a_signer_needs_a_long_key_and_a_short_life() {
    let is_taken = |bytes: usize, seconds| Signer::new(&vec![1; bytes], SignedDuration::from_secs(seconds)).is_ok();
    assert!(is_taken(32, 60) && is_taken(32, 24 * 3600));
    for (bytes, seconds) in [(31, 3600), (0, 3600), (32, 59), (32, 24 * 3600 + 1), (32, 0), (32, -60)] {
        assert!(!is_taken(bytes, seconds), "{bytes} bytes, {seconds} seconds");
    }
}

/// During a change of the secret both work, over REST, over gRPC and for a token.
#[test]
fn a_replaced_secret_works_until_its_time_is_over() {
    use sha2::{Digest as _, Sha512};

    let now = Timestamp::from_second(1_790_000_000).unwrap();
    let mut client = Client::new("key", "new", Mode::Live);
    client.previous = Some((Secret::new("old"), now));
    let clients = Clients::new([client]);
    let is_taken = |secret: &str, at: Timestamp| {
        let second = at.as_second();
        let signature = hex::encode(Sha512::digest(format!("key{secret}{second}")));
        let header = format!("ABEDS apikey=key,signature={signature},timestamp={second}");
        let rest = partner::verify(&clients, &header, at).is_ok();
        assert_eq!(partner::authenticate_grpc(&clients, &header, at).is_ok(), rest);
        let exchanged = partner::with_secret(&clients, "key", &Secret::new(secret), at);
        assert_eq!(exchanged.is_some(), rest);
        (rest, exchanged.and_then(|(_, until)| until))
    };
    let before = now - SignedDuration::from_secs(1);
    assert_eq!(is_taken("old", before), (true, Some(now)));
    assert_eq!(is_taken("old", now), (false, None));
    for at in [before, now] {
        assert_eq!(is_taken("new", at), (true, None));
        assert_eq!(is_taken("", at), (false, None));
    }
    assert!(partner::with_secret(&clients, "nobody", &Secret::new(""), now).is_none());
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
                "modules": client.modules.to_names().unwrap_or_default(),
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
        let modules = parsed.unwrap_or_default().to_names().unwrap_or_default();
        assert_eq!(json!(modules), case["modules"], "{raw:?}");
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
