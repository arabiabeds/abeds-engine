//! The pages of the portal, what developers of partners find there, the host of the session log, and the partner API at
//! the address of the portal. Also whether every address of the Go service is here. Needs the test database: see
//! `parity/test-db`.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read as _};
use std::sync::LazyLock;

use abeds_auth::portal::Session;
use abeds_auth::session::SessionKey;
use abeds_auth::{Clients, password};
use abeds_db::portal_users::{self, NewAccount};
use jiff::{SignedDuration, Timestamp};
use laravel::http::Method;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use regex::Regex;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha512};

const SESSION_SECRET: &str = "synthetic-session-secret";
const PORTAL: &str = "http://engine.example.com";
const LOG: &str = "http://log.example.com";
const AGENTS: &str = "http://agents.example.com";

/// Addresses of the Go service that are not here under their own name, and why.
const ELSEWHERE: [(&str, &str); 7] = [
    ("GET /assets/{path...}", "Go has no such folder either"),
    ("GET /brand/tokens.css", "one of the files in /brand"),
    ("GET /dev/postman/collection.json", "one of the files in /dev/postman"),
    ("GET /dev/postman/environment.json", "one of the files in /dev/postman"),
    ("GET /internal/v1/", "says that there is nothing, and so do we"),
    (
        "POST /internal/v1/sync/content",
        "asks the suppliers, which is not done here",
    ),
    (
        "POST /internal/v1/sync/geography",
        "asks the suppliers, which is not done here",
    ),
];

fn with_all_sites() -> Application {
    app::testing::configure()
        .with_envs([
            ("APP_URL", PORTAL),
            ("RETAIL_HOST", "agents.example.com"),
            ("SESSION_LOG_HOST", "log.example.com"),
            ("SESSION_SECRET", SESSION_SECRET),
        ])
        .create()
}

/// Somebody who is signed in to the portal.
struct Person(String);

impl Person {
    async fn new(role: &'static str, organization_id: Option<i64>) -> laravel::Result<Self> {
        let new = NewAccount {
            username: role,
            password_hash: password::make("a good password").await?,
            role,
            organization_id,
        };
        portal_users::create(new, "test").await?;
        let session = Session {
            username: role.to_owned(),
            expires_at: Timestamp::now() + SignedDuration::from_hours(1),
            selected_organization_id: None,
        };
        let session = session.seal(&SessionKey::new(SESSION_SECRET));
        Ok(Self(format!("abeds_session={session}")))
    }

    async fn opens(&self, app: &Application, address: &str) -> TestResponse {
        app.get(address).header("cookie", &self.0).await
    }

    /// The status and where it leads.
    async fn is_sent(&self, app: &Application, address: &str) -> (u16, String) {
        sent(&self.opens(app, address).await)
    }
}

fn sent(response: &TestResponse) -> (u16, String) {
    let location = response.header("location").unwrap_or_default();
    (response.status().as_u16(), location.to_owned())
}

/// The addresses that a script of the pages draws something for. A part in brackets is about one of a kind.
fn drawn_by(script: &str) -> Vec<String> {
    let routes = Regex::new(r"addRoute\('[^']+', /\^(\S+)\$/,").unwrap();
    let routes = routes.captures_iter(script).map(|route| route[1].to_owned());
    routes
        .map(|route| route.replace("([^/]+)", "7").replace(r"\/", "/"))
        .collect()
}

/// Everything that a page asks for, directly or through its scripts and stylesheets, from the address of the page.
async fn loaded_by(app: &Application, site: &str, page: &TestResponse) -> BTreeSet<String> {
    static NAMED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r#"(?:src|href)="(/[^"$]+\.(?:css|js|svg)(?:[?#][^"]*)?)""#,
            r#"|(?:from|import) ?\(?'(\.[^']+\.js)'"#,
            r#"|'(/[a-z]+\.(?:css|js|svg))"#,
            r#"|url\(['"]?([^'")]+)"#,
        ))
        .unwrap()
    });
    let (mut found, mut unread) = (BTreeSet::new(), vec![("/".to_owned(), page.text())]);
    while let Some((path, text)) = unread.pop() {
        let base = url::Url::parse(site).unwrap().join(&path).unwrap();
        for named in NAMED.captures_iter(&text) {
            let name = named.iter().skip(1).flatten().next().unwrap().as_str();
            let address = base.join(name).unwrap();
            // The log shows no map, and the stylesheet of the map names pictures of controls that ours does not have.
            let is_of_the_map = path == "/leaflet.css" || (site == LOG && name.starts_with("/leaflet"));
            if is_of_the_map || name.starts_with("data:") || !found.insert(address.path().to_owned()) {
                continue;
            }
            let file = app.get(address.as_str()).await;
            assert_eq!(file.status(), 200, "{path} asks {site} for {address}");
            if [".css", ".js"].iter().any(|ending| address.path().ends_with(ending)) {
                unread.push((address.path().to_owned(), file.text()));
            }
        }
    }
    found
}

#[laravel::test(app = with_all_sites)]
async fn everybody_signs_in_before_there_is_a_page(app: Application) -> laravel::Result<()> {
    let nobody = app.get(format!("{PORTAL}/login")).await;
    assert_eq!(nobody.status(), 503);
    let how = body(&nobody)["error"]["message"].take();
    assert!(how.as_str().unwrap().contains("PORTAL_USERS"), "{how}");

    let operator = Person::new("operator", Some(1)).await?;
    for (address, location) in [
        ("/", "/login?next=%2F"),
        ("/bookings?limit=5", "/login?next=%2Fbookings%3Flimit%3D5"),
        ("/admin/mapping", "/login?next=%2Fadmin%2Fmapping"),
        ("/admin/organizations", "/login?next=%2Fadmin%2Forganizations"),
        ("/dev", "/login?next=%2Fdev"),
        ("/dev/openapi.json", "/login?next=%2Fdev%2Fopenapi.json"),
        ("/dev/sdk/dotnet.zip", "/login?next=%2Fdev%2Fsdk%2Fdotnet.zip"),
        (r"/login?next=/%5Celsewhere.example", "/login"),
        ("/login?next=//elsewhere.example", "/login"),
    ] {
        let response = app.get(format!("{PORTAL}{address}")).await;
        assert_eq!(sent(&response), (303, location.to_owned()), "{address}");
    }
    let sign_in = app.get(format!("{PORTAL}/login?next=%2Fbookings")).await;
    assert_eq!(sign_in.status(), 200);
    assert!(sign_in.text().contains(r#"src="/login.js""#));

    let keys = app
        .get(format!("{PORTAL}/dev/api/keys"))
        .header("accept", "application/json");
    assert_eq!(keys.await.status(), 401);
    let (status, location) = operator.is_sent(&app, &format!("{PORTAL}/login")).await;
    assert_eq!((status, &*location), (303, "/"));
    Ok(())
}

#[laravel::test(app = with_all_sites)]
async fn every_screen_has_an_address(app: Application) -> laravel::Result<()> {
    let owner = Person::new("platform_owner", None).await?;
    let screens = drawn_by(include_str!("../resources/web/app.js"));
    assert!(screens.len() > 15, "{screens:?}");
    for screen in screens {
        let page = owner.opens(&app, &format!("{PORTAL}{screen}")).await;
        assert_eq!(page.status(), 200, "{screen}");
        assert_eq!(page.header("content-type"), Some("text/html; charset=utf-8"));
        assert!(page.text().contains(r#"src="/app.js""#), "{screen}");
    }
    Ok(())
}

#[laravel::test(app = with_all_sites)]
async fn a_role_opens_its_own_pages(app: Application) -> laravel::Result<()> {
    let viewer = Person::new("viewer", Some(1)).await?;
    let developer = Person::new("developer", Some(1)).await?;
    let operator = Person::new("operator", Some(1)).await?;
    let owner = Person::new("platform_owner", None).await?;
    let sent = async |person: &Person, address: &str| {
        let (status, location) = person.is_sent(&app, &format!("{PORTAL}{address}")).await;
        if location.is_empty() {
            status.to_string()
        } else {
            location
        }
    };
    for (address, expected) in [
        ("/", ["200", "/dev", "200", "200"]),
        ("/admin/users", ["200", "/dev", "200", "200"]),
        ("/admin/organizations", ["403", "/dev", "403", "200"]),
        ("/dev", ["200"; 4]),
        ("/dev/keys", ["200"; 4]),
        ("/dev/api/keys", ["200"; 4]),
    ] {
        let mut answers = Vec::new();
        for person in [&viewer, &developer, &operator, &owner] {
            answers.push(sent(person, address).await);
        }
        assert_eq!(answers, expected, "{address}");
    }
    let refused = viewer.opens(&app, &format!("{PORTAL}/admin/organizations")).await;
    let message = "only platform owners may switch Organization context";
    assert_eq!(body(&refused)["error"]["message"], message);
    Ok(())
}

#[laravel::test(app = with_all_sites)]
async fn a_page_finds_everything_it_loads(app: Application) -> laravel::Result<()> {
    let operator = Person::new("operator", Some(1)).await?;
    for (address, at_least) in [
        (format!("{PORTAL}/"), 30),
        (format!("{PORTAL}/dev"), 6),
        (format!("{PORTAL}/dev/keys"), 4),
        (format!("{LOG}/admin/sessions"), 9),
    ] {
        let page = operator.opens(&app, &address).await;
        let (site, _) = address.rsplit_once(".com").unwrap();
        let files = loaded_by(&app, &format!("{site}.com"), &page).await;
        assert!(files.len() >= at_least, "{address} loads only {files:?}");
    }
    for site in [PORTAL, LOG, AGENTS] {
        // Without a session, because nobody has one there.
        let page = app.get(format!("{site}/login")).await;
        assert!(!loaded_by(&app, site, &page).await.is_empty(), "{site}");
    }
    Ok(())
}

/// The scripts ask for these under addresses that they put together themselves.
#[laravel::test(app = with_all_sites)]
async fn a_page_tells_its_scripts_what_is_in_the_files(app: Application) -> laravel::Result<()> {
    let operator = Person::new("operator", Some(1)).await?;
    let page = operator.opens(&app, &format!("{PORTAL}/")).await.text();
    let (_, rest) = page.split_once(r#"<meta name="ab-asset-manifest" content=""#).unwrap();
    let (files, _) = rest.split_once('"').unwrap();
    let files: Vec<_> = files.split(' ').map(|file| file.split_once('=').unwrap()).collect();
    let names: Vec<_> = files.iter().map(|(path, _)| *path).collect();
    assert_eq!(names, ["/icons.svg", "/leaflet.js", "/leaflet.css"]);
    for (path, hash) in files {
        let file = app.get(format!("{PORTAL}{path}?v={hash}")).await;
        let kept = file.header("cache-control");
        assert_eq!(kept, Some("public, max-age=31536000, immutable"), "{path}");
    }
    Ok(())
}

/// The addresses are written down by `parity/goldens/addresses/record.sh`. What they answer is compared in other tests.
#[laravel::test(app = with_all_sites)]
async fn every_address_of_the_go_service_is_here(app: Application) -> laravel::Result<()> {
    let names = Regex::new(r"\{[^}]*\}").unwrap();
    let nameless = |method: &str, path: &str| format!("{method} {}", names.replace_all(path, "1"));
    let list = app.command("route:list --json").await;
    let mut here = BTreeSet::new();
    for route in serde_json::from_str::<Vec<Value>>(list.output())? {
        let methods = route["methods"].as_array().unwrap().iter();
        here.extend(methods.map(|method| nameless(method.as_str().unwrap(), route["uri"].as_str().unwrap())));
    }

    let mut missing = Vec::new();
    for address in include_str!("../parity/goldens/addresses/addresses.txt").lines() {
        let (method, path) = address.split_once(' ').unwrap();
        let ours = nameless(method, path);
        let is_here = if path.starts_with("/api/v1/") || path.starts_with("/client/v1/") {
            // The partner API is not in the list. Without a key it only says whether there is something.
            let (method, path) = ours.split_once(' ').unwrap();
            let method = Method::from_bytes(method.as_bytes()).unwrap();
            app.request(method, format!("{PORTAL}{path}")).await.status() != 404
        } else {
            here.contains(&ours)
        };
        if !is_here {
            missing.push(address);
        }
    }
    assert_eq!(missing, ELSEWHERE.map(|(address, _)| address));
    Ok(())
}

/// Nobody gets in without a session, and who may only look gets in where everybody does. What the others may do is
/// compared where their subjects are. A request that does not ask for JSON is sent to the sign-in page instead.
#[laravel::test(app = with_all_sites)]
async fn the_api_of_the_portal_is_closed(app: Application) -> laravel::Result<()> {
    let viewer = Person::new("viewer", Some(1)).await?;
    let names = Regex::new(r"\{[^}]*\}").unwrap();
    let mut open = Vec::new();
    for address in include_str!("../parity/goldens/addresses/addresses.txt").lines() {
        let (method, path) = address.split_once(' ').unwrap();
        let is_elsewhere = ELSEWHERE.iter().any(|(elsewhere, _)| *elsewhere == address);
        if !path.starts_with("/internal/v1/") || is_elsewhere {
            continue;
        }
        let method = Method::from_bytes(method.as_bytes()).unwrap();
        let ask = || {
            let target = format!("{PORTAL}{}", names.replace_all(path, "1"));
            app.request(method.clone(), target).header("accept", "application/json")
        };
        assert_eq!(ask().await.status(), 401, "{address}");
        if ask().header("cookie", &viewer.0).await.status() != 403 {
            open.push(address);
        }
    }
    let for_everybody = [
        "GET /internal/v1/organization-settings",
        "POST /internal/v1/search/by-location",
        "POST /internal/v1/search/by-property",
    ];
    assert_eq!(open, for_everybody);
    Ok(())
}

#[laravel::test(app = with_all_sites)]
async fn an_address_that_does_not_exist_says_so(app: Application) -> laravel::Result<()> {
    let operator = Person::new("operator", Some(1)).await?;
    for address in [
        "/nothing",
        "/README.md",
        "/index.html",
        "/dev.html",
        "/log/app.js",
        "/retail/app.js",
        "/dev/proto/..%2f..%2f.env",
        "/brand/..%2f..%2f..%2f.env",
        "/api/version",
    ] {
        let response = operator.opens(&app, &format!("{PORTAL}{address}")).await;
        assert_eq!(response.status(), 404, "{address}");
        assert!(!response.text().contains("resources"), "{address}");
    }
    // Somebody who mistypes an address reads a page, and a script reads what it always reads.
    let page = app.get(format!("{PORTAL}/nothing")).header("accept", "text/html").await;
    assert_eq!(page.header("content-type"), Some("text/html; charset=utf-8"));
    for (method, address) in [
        (Method::GET, "/internal/v1/nothing"),
        (Method::POST, "/internal/v1/nothing"),
        (Method::GET, "/portal/nothing"),
    ] {
        let request = app.request(method.clone(), format!("{PORTAL}{address}"));
        let response = request.header("cookie", &operator.0).await;
        assert_eq!(response.status(), 404, "{address}");
        let message = format!("no such endpoint: {method} {address}");
        assert_eq!(body(&response)["error"]["message"], message);
    }
    let signed_out = app.get(format!("{PORTAL}/internal/v1/nothing")).await;
    assert_eq!(signed_out.status(), 401);
    Ok(())
}

#[laravel::test(app = with_all_sites)]
async fn a_developer_finds_a_key_that_works(app: Application) -> laravel::Result<()> {
    let developer = Person::new("developer", Some(1)).await?;
    let operator = Person::new("operator", Some(1)).await?;
    let keys = async |person: &Person| {
        let response = person.opens(&app, &format!("{PORTAL}/dev/api/keys")).await;
        assert_eq!(response.header("cache-control"), Some("no-store"));
        body(&response)
    };
    let first = keys(&developer).await;
    let key = &first["keys"][0];
    assert_eq!(first["keys"].as_array().unwrap().len(), 1);
    assert_eq!((&key["mode"], &key["status"]), (&json!("test"), &json!("active")));
    assert!(key["created_at"].as_str().unwrap().ends_with('Z'), "{key}");
    // It works at once, and the next visit finds the same one.
    let clients = app.resolve::<Clients>().await;
    let client = clients.find(key["api_key"].as_str().unwrap()).unwrap();
    assert_eq!(client.secret.expose(), key["api_secret"].as_str().unwrap());
    assert_eq!(keys(&developer).await, first);
    // Whoever is no developer gets a key from us.
    assert_eq!(keys(&operator).await["keys"], json!([]));
    Ok(())
}

#[laravel::test(app = with_all_sites)]
async fn a_developer_takes_everything_for_a_client_along(app: Application) -> laravel::Result<()> {
    let developer = Person::new("developer", Some(1)).await?;
    let operator = Person::new("operator", Some(1)).await?;
    for (address, name, kind) in [
        (
            "openapi.json",
            "arabiabeds-partner-api-v1.openapi.json",
            "application/json",
        ),
        (
            "postman/collection.json",
            "abeds-partner-api.postman_collection.json",
            "application/json",
        ),
        (
            "postman/environment.json",
            "abeds-partner-api.postman_environment.json",
            "application/json",
        ),
        ("proto/abeds-protos.zip", "abeds-protos.zip", "application/zip"),
        ("proto/search.proto", "search.proto", "text/plain; charset=utf-8"),
        ("sdk/dotnet.zip", "abeds-dotnet-sdk.zip", "application/zip"),
    ] {
        let file = developer.opens(&app, &format!("{PORTAL}/dev/{address}")).await;
        assert_eq!(file.status(), 200, "{address}");
        assert_eq!(file.header("content-type"), Some(kind), "{address}");
        let disposition = file.header("content-disposition").unwrap();
        assert!(
            disposition.starts_with("attachment") && disposition.contains(name),
            "{disposition}"
        );
        let kept = file.header("cache-control").unwrap();
        assert!(
            kept.contains("no-cache") && kept.contains("private"),
            "{address}: {kept}"
        );
    }

    let whole = operator.opens(&app, &format!("{PORTAL}/dev/openapi.json")).await;
    assert!(
        whole
            .header("content-disposition")
            .unwrap()
            .contains("abeds-openapi.json")
    );
    assert!(body(&whole)["paths"]["/internal/v1/clients"].is_object());

    let protos = unpacked(
        &developer
            .opens(&app, &format!("{PORTAL}/dev/proto/abeds-protos.zip"))
            .await,
    );
    let search = developer.opens(&app, &format!("{PORTAL}/dev/proto/search.proto")).await;
    assert_eq!(protos["abeds/v1/search.proto"], *search.bytes());
    assert_eq!(protos.len(), 7);
    let sdk = unpacked(&developer.opens(&app, &format!("{PORTAL}/dev/sdk/dotnet.zip")).await);
    assert!(sdk.contains_key("README.md"), "{:?}", sdk.keys());

    let unknown = developer
        .opens(&app, &format!("{PORTAL}/dev/proto/nothing.proto"))
        .await;
    assert_eq!(unknown.status(), 404);
    let message = body(&unknown)["error"]["message"].take();
    assert!(
        message.as_str().unwrap().contains("/dev/proto/abeds-protos.zip"),
        "{message}"
    );
    Ok(())
}

fn unpacked(archive: &TestResponse) -> BTreeMap<String, Vec<u8>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(archive.bytes().to_vec())).unwrap();
    let files = 0..archive.len();
    let files = files.map(|at| {
        let mut file = archive.by_index(at).unwrap();
        let mut contents = Vec::new();
        file.read_to_end(&mut contents).unwrap();
        (file.name().unwrap().into_owned(), contents)
    });
    files.collect()
}

#[laravel::test(app = with_all_sites)]
async fn the_host_of_the_session_log_has_nothing_else(app: Application) -> laravel::Result<()> {
    let operator = Person::new("operator", Some(1)).await?;
    let viewer = Person::new("viewer", Some(1)).await?;
    for screen in ["/admin/sessions", "/admin/sessions/7"] {
        let page = operator.opens(&app, &format!("{LOG}{screen}")).await;
        assert_eq!(page.status(), 200, "{screen}");
        assert!(page.text().contains(r#"src="/log/app.js""#), "{screen}");
        assert_eq!(page.header("x-robots-tag"), Some("noindex, nofollow"));
        let signed_out = app.get(format!("{LOG}{screen}")).await;
        assert!(sent(&signed_out).1.starts_with("/login?next=%2Fadmin%2Fsessions"));
        assert_eq!(viewer.opens(&app, &format!("{LOG}{screen}")).await.status(), 403);
    }
    for address in ["/", "/admin", "/admin/organizations"] {
        let response = operator.is_sent(&app, &format!("{LOG}{address}")).await;
        assert_eq!(response, (303, "/admin/sessions".to_owned()), "{address}");
    }
    assert_eq!(operator.opens(&app, &format!("{LOG}/portal/me")).await.status(), 200);
    let sessions = operator.opens(&app, &format!("{LOG}/internal/v1/sessions")).await;
    // Nothing is logged in a test, and the answer says so.
    let message = body(&sessions)["error"]["message"].take();
    assert!(message.as_str().unwrap().contains("SESSION_LOG_DIR"), "{message}");
    assert_eq!(app.get(format!("{LOG}/health")).await.status(), 200);

    for address in [
        "/bookings",
        "/admin/users",
        "/dev",
        "/app.js",
        "/pages-admin.js",
        "/internal/v1/clients",
        "/client/v1/health",
        "/retail/v1/me",
        "/api/v1/health",
    ] {
        let response = operator.opens(&app, &format!("{LOG}{address}")).await;
        assert_eq!(response.status(), 404, "{address}");
        let message = body(&response)["error"]["message"].take();
        assert_eq!(message, format!("no such endpoint: GET {address}"));
    }
    Ok(())
}

/// The pages of the portal call it there, and so do partners.
#[laravel::test(app = with_all_sites)]
async fn the_partner_api_is_at_the_address_of_the_portal(app: Application) -> laravel::Result<()> {
    app::testing::store_partner_keys("live-key:live-secret:live:Partner::abeds").await?;
    app::prepare().await?;
    assert_eq!(app.get(format!("{PORTAL}/health")).await.status(), 200);
    let search = async |site: &str, checkin: &str| {
        let place = json!({"destination": "Nowhere", "checkin": checkin, "checkout": "2099-06-03"});
        let request = app.post(format!("{site}/client/v1/search/by-location")).json(place);
        request.header("authorization", signed()).await
    };
    let found = search(PORTAL, "2099-06-01").await;
    assert_eq!(
        (found.status().as_u16(), &body(&found)["total_matched"]),
        (200, &json!(0))
    );
    // The framework would take the space away, and the date would be a good one.
    assert_eq!(search(PORTAL, " 2099-06-01").await.status(), 400);
    for site in [LOG, AGENTS] {
        assert_eq!(search(site, "2099-06-01").await.status(), 404, "{site}");
    }
    let unknown = app.get(format!("{PORTAL}/client/v1/nothing")).await;
    assert_eq!(
        body(&unknown)["error"]["message"],
        "no such endpoint: GET /client/v1/nothing"
    );

    // The browser of our own staff has a session instead of a key.
    let operator = Person::new("operator", Some(1)).await?;
    let properties = operator
        .opens(&app, &format!("{PORTAL}/client/v1/content/properties?limit=1"))
        .await;
    assert_eq!(properties.status(), 200, "{}", properties.text());
    Ok(())
}

/// Whoever watches the service reads it with a token, and our staff in the browser.
#[laravel::test(app = with_all_sites)]
async fn the_server_tells_how_it_is_doing(app: Application) -> laravel::Result<()> {
    app::testing::store_partner_keys("live-key:live-secret:live:Partner::abeds").await?;
    app::prepare().await?;
    let operator = Person::new("operator", Some(1)).await?;
    let viewer = Person::new("viewer", Some(1)).await?;
    operator.opens(&app, &format!("{PORTAL}/admin/users")).await;
    let place = json!({"destination": "Nowhere", "checkin": "2099-06-01", "checkout": "2099-06-03"});
    let search = app.post(format!("{PORTAL}/client/v1/search/by-location")).json(place);
    search.header("authorization", signed()).await;
    app.get(format!("{PORTAL}/client/v1/nothing")).await;
    for (address, status) in [("/client/v1/search/by-location", 404), ("/admin/users", 405)] {
        let made_up = Method::from_bytes(b"MADEUP").unwrap();
        let answer = app.request(made_up, format!("{PORTAL}{address}")).await;
        assert_eq!(answer.status(), status, "{address}");
    }

    let metrics = operator.opens(&app, &format!("{PORTAL}/metrics")).await;
    assert_eq!(
        metrics.header("content-type"),
        Some("text/plain; version=0.0.4; charset=utf-8")
    );
    let metrics = metrics.text();
    for line in [
        r#"abeds_http_request_duration_ms_count{route="GET /admin/{*rest}",status="200"} "#,
        r#"abeds_http_request_duration_ms_count{route="POST /client/v1/search/by-location",status="200"} "#,
        r#"abeds_http_request_duration_ms_count{route="unmatched",status="404"} "#,
        r#"abeds_search_stage_duration_ms_count{stage="filter"} "#,
        "abeds_offer_registry_entries 0\n",
        "abeds_db_pool_max_conns 25\n",
        "abeds_db_pool_acquired_conns ",
    ] {
        assert!(metrics.contains(line), "{line} is not in {metrics}");
    }
    // Each new name is kept until the process ends, so nobody outside may bring one.
    assert!(!metrics.contains("MADEUP"), "{metrics}");
    assert_eq!(viewer.opens(&app, &format!("{PORTAL}/metrics")).await.status(), 403);
    assert_eq!(app.get(format!("{PORTAL}/metrics")).await.status(), 401);
    assert_eq!(operator.opens(&app, &format!("{LOG}/metrics")).await.status(), 404);
    Ok(())
}

fn signed() -> String {
    let now = Timestamp::now().as_second();
    let signature = hex::encode(Sha512::digest(format!("live-keylive-secret{now}")));
    format!("ABEDS APIKey=live-key,Signature={signature},timestamp={now}")
}

fn body(response: &TestResponse) -> Value {
    serde_json::from_str(&response.text()).unwrap_or_default()
}
