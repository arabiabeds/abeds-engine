//! What the recorded answers of the retail site leave out: where it is served, how sign-ins are slowed down, and the
//! rules that protect an agency from itself. Needs the test database: see `parity/test-db`.

use std::ops::RangeInclusive;
use std::sync::Arc;

use abeds_auth::password;
use abeds_auth::retail::Retail;
use abeds_search::{FxTable, SearchService};
use jiff::{SignedDuration, Timestamp};
use laravel::db;
use laravel::testing::prelude::*;
use laravel::testing::{TestRequest, TestResponse};
use serde_json::{Value, json};

const SITE: &str = "http://agents.example.com";

fn with_site() -> Application {
    app::testing::configure()
        .with_envs([
            ("APP_URL", "http://engine.example.com"),
            ("RETAIL_HOST", "agents.example.com"),
            ("SESSION_SECRET", "synthetic-session-secret"),
        ])
        .create()
}

/// Nothing prepares a database here, and nothing reads one.
fn in_production() -> Application {
    app::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_ENV", "production"),
            ("APP_DEBUG", "false"),
            ("APP_KEY", "base64:BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc="),
            ("APP_URL", "https://engine.example.com"),
            ("CACHE_STORE", "memory"),
            ("DATABASE_URL", "postgres://postgres@127.0.0.1:5435/abeds_test"),
            ("OTEL_SDK_DISABLED", "true"),
            ("SESSION_DRIVER", "memory"),
            ("RETAIL_HOST", "agents.example.com"),
            ("SESSION_SECRET", "synthetic-session-secret"),
        ])
        .create()
}

#[laravel::test(app = with_site)]
async fn the_retail_host_serves_the_retail_site_only(app: Application) {
    for address in ["/client/v1/session", "/retail/v1/nothing", "/app.js", "/index.html"] {
        let response = app.get(format!("{SITE}{address}")).await;
        let error = &error(&response)["message"];
        assert_eq!(response.status(), 404, "{address}");
        assert!(
            error.as_str().unwrap().starts_with("no such endpoint: GET /"),
            "{error}"
        );
    }
    app.get("/app.js").await.assert_ok();
    let elsewhere = app.get("/retail/v1/me").await;
    assert_eq!(elsewhere.status(), 404);
    let elsewhere = app.post("/retail/v1/auth/login").json(json!({})).await;
    assert_eq!(elsewhere.status(), 404);
}

#[laravel::test(app = with_site)]
async fn an_agent_signs_in_before_there_is_a_page(app: Application) -> laravel::Result<()> {
    let agency_id = agency(None, "Pages").await?;
    let user_id = user(agency_id, "pages@parity.example", "admin").await?;
    let sent_to = async |address: &str| {
        let response = app.get(format!("{SITE}{address}")).await;
        let location = response.header("location").unwrap_or_default().to_owned();
        (response.status().as_u16(), location)
    };
    for (address, location) in [
        ("/", "/login"),
        ("/bookings?limit=5", "/login?next=%2Fbookings"),
        ("/hotels/abd/ö", "/login?next=%2Fhotels%2Fabd%2F%C3%B6"),
        (r"/login?next=/%5Celsewhere.example", "/login"),
        ("/login?next=//elsewhere.example", "/login"),
    ] {
        assert_eq!(sent_to(address).await, (303, location.to_owned()), "{address}");
    }
    let page = app.get(format!("{SITE}/login?next=%2Fbookings")).await;
    page.assert_ok();
    assert!(page.text().contains(r#"id="login-form""#));

    let page = async |address: &str| {
        signed_in(&app, user_id, app.get(format!("{SITE}{address}")))
            .await
            .await
    };
    for address in script_addresses() {
        let page = page(&address).await;
        assert_eq!(page.status(), 200, "{address}");
        assert_eq!(page.header("content-type"), Some("text/html; charset=utf-8"));
        assert!(page.text().contains(r#"src="/retail/app.js""#), "{address}");
    }
    let sign_in = page("/login").await;
    assert_eq!(
        (sign_in.status().as_u16(), sign_in.header("location")),
        (303, Some("/"))
    );
    Ok(())
}

/// The addresses that the script of the pages draws something for. Those that go on are about one of a kind.
fn script_addresses() -> Vec<String> {
    let script = include_str!("../resources/web/retail/app.js");
    let paths = script
        .split("path: '")
        .skip(1)
        .map(|rest| rest.split('\'').next().unwrap());
    let addresses: Vec<_> = paths
        .map(|path| {
            if path.ends_with('/') && path.len() > 1 {
                format!("{path}7")
            } else {
                path.to_owned()
            }
        })
        .collect();
    assert!(addresses.len() > 10, "{addresses:?}");
    addresses
}

#[laravel::test(app = with_site)]
async fn a_page_names_its_files_by_what_is_in_them(app: Application) {
    let get = |address: &str| app.get(format!("{SITE}{address}"));
    let page = get("/login").await;
    assert_eq!(page.header("cache-control"), Some("no-cache"));
    let html = page.text();
    let named: Vec<_> = html.split('"').filter(|text| text.contains("?v=")).collect();
    assert_eq!(named.len(), 4, "{named:?}");
    for address in named {
        let file = get(address).await;
        assert_eq!(file.status(), 200, "{address}");
        assert_eq!(
            file.header("cache-control"),
            Some("public, max-age=31536000, immutable")
        );
        // What stands under the address of another content is asked for again.
        let (path, _) = address.split_once('?').unwrap();
        for address in [path.to_owned(), format!("{path}?v=0123456789ab")] {
            let file = get(&address).await;
            assert_eq!(file.header("cache-control"), Some("no-cache"), "{address}");
        }
    }
    // A module that is loaded under two addresses is there twice.
    assert!(html.contains(r#"src="/retail/login.js""#));

    let etag = page.header("etag").unwrap();
    let again = get("/login").header("if-none-match", etag).await;
    assert_eq!((again.status().as_u16(), &*again.text()), (304, ""));
}

#[laravel::test(app = with_site)]
async fn only_what_the_pages_load_is_a_file(app: Application) {
    let get = |address: &str| app.get(format!("{SITE}{address}"));
    for (address, kind) in [
        ("/retail/app.js", "text/javascript; charset=utf-8"),
        ("/retail/i18n/tr.json", "application/json"),
        ("/retail/flags/tr.svg", "image/svg+xml"),
        ("/brand/fonts/DGAgnadeen-Regular.ttf", "font/ttf"),
        ("/brand/tokens.css", "text/css; charset=utf-8"),
        ("/icons.svg", "image/svg+xml"),
        ("/leaflet.js", "text/javascript; charset=utf-8"),
    ] {
        let file = get(address).await;
        assert_eq!(
            (file.status().as_u16(), file.header("content-type")),
            (200, Some(kind)),
            "{address}"
        );
        let is_shared = !address.starts_with("/retail/");
        assert_eq!(app.get(address).await.status() == 200, is_shared, "{address}");
    }
    for address in [
        "/retail/index.html",
        "/retail/nothing.js",
        "/retail/flags/LICENSE",
        "/retail/%2e%2e/%2e%2e/js/app.js",
        "/retail/..%2f..%2fjs/app.js",
        "/retail//etc/hosts.js",
    ] {
        assert_eq!(get(address).await.status(), 404, "{address}");
    }
    let packed = get("/retail/app.css").header("accept-encoding", "gzip, br").await;
    assert_eq!(packed.header("content-encoding"), Some("gzip"));
    assert!(packed.bytes().len() < 40_000);
    let small = get("/retail/flags/tr.svg").header("accept-encoding", "gzip").await;
    assert_eq!(small.header("content-encoding"), None);
}

#[laravel::test(app = in_production)]
async fn a_browser_runs_nothing_but_our_own_scripts(app: Application) {
    for address in ["/login", "/retail/app.js", "/retail/v1/me", "/nothing"] {
        let response = app.get(format!("https://agents.example.com{address}")).await;
        let policy = response.header("content-security-policy").unwrap();
        assert!(
            policy.starts_with("default-src 'self'; script-src 'self' https://static"),
            "{policy}"
        );
        assert!(!policy.contains("  "), "{policy}");
        assert_eq!(response.header("x-frame-options"), Some("DENY"), "{address}");
        assert_eq!(response.header("x-content-type-options"), Some("nosniff"), "{address}");
        assert!(response.header("strict-transport-security").is_some(), "{address}");
    }
    // Our own staff never enters a card.
    let elsewhere = app.get("https://engine.example.com/app.js").await;
    let policy = elsewhere.header("content-security-policy").unwrap();
    assert!(policy.starts_with("default-src 'self'; script-src 'self' https://static"));
    assert!(!policy.contains("stripe") && !policy.contains("checkout"), "{policy}");
}

#[laravel::test(app = with_site)]
async fn the_site_says_whether_it_works(app: Application) {
    let health = app.get(format!("{SITE}/health")).await;
    health.assert_ok();
    let health = body(&health);
    assert_eq!((&health["status"], &health["db"]), (&json!("healthy"), &json!("up")));
}

#[laravel::test(app = in_production)]
async fn both_hosts_are_answered_in_production(app: Application) {
    let me = |host: &str| app.get(format!("https://{host}/retail/v1/me"));
    assert_eq!(me("agents.example.com").await.status(), 401);
    let elsewhere = me("engine.example.com").await;
    assert_eq!(elsewhere.status(), 404, "{:?}", elsewhere.error());
    assert_eq!(me("elsewhere.example.org").await.status(), 400);
}

#[laravel::test(app = with_site)]
async fn guessing_passwords_is_slowed_down(app: Application) -> laravel::Result<()> {
    let agency = agency(None, "Root").await?;
    user(agency, "ada@example.com", "admin").await?;
    let sign_in = |password: &str| {
        let credentials = json!({"email": "ada@example.com", "password": password});
        app.post(format!("{SITE}/retail/v1/auth/login")).json(credentials)
    };
    for _ in 0..8 {
        assert_eq!(sign_in("wrong").await.status(), 401);
    }
    let refused = sign_in("a good password").await;
    assert_eq!(refused.status(), 429);
    let seconds: i64 = refused.header("retry-after").unwrap().parse().unwrap();
    assert!((890..=901).contains(&seconds), "{seconds}");
    let message = format!("too many failed sign-in attempts; try again in {seconds} seconds");
    assert_eq!(error(&refused)["message"], json!(message));
    Ok(())
}

/// Traefik calls the server and names Cloudflare, which has called it, and Cloudflare names the caller.
#[laravel::test(app = with_site)]
async fn wrong_passwords_count_for_the_caller_whatever_it_claims(app: Application) -> laravel::Result<()> {
    let agency = agency(None, "Root").await?;
    user(agency, "ada@example.com", "admin").await?;
    let sign_in = |caller: &str, claimed: &str, password: &str| {
        let request = app.post(format!("{SITE}/retail/v1/auth/login")).with_ip([10, 0, 1, 2]);
        request
            .header("x-forwarded-for", format!("{claimed}, 162.158.1.1"))
            .header("cf-connecting-ip", caller)
            .json(json!({"email": "ada@example.com", "password": password}))
    };
    for attempt in 0..8 {
        let (caller, claimed) = (format!("2001:db8::{attempt}"), format!("192.0.2.{attempt}"));
        assert_eq!(sign_in(&caller, &claimed, "wrong").await.status(), 401);
    }
    let again = sign_in("2001:db8::8", "192.0.2.8", "a good password").await;
    assert_eq!(again.status(), 429, "it is still the same network");
    let neighbour = sign_in("2001:db8:0:1::8", "192.0.2.8", "a good password").await;
    assert_eq!(neighbour.status(), 200, "somebody else");
    Ok(())
}

#[laravel::test(app = with_site)]
async fn a_request_names_one_host(app: Application) {
    let me = |forwarded: &str| {
        let request = app
            .get(format!("{SITE}/retail/v1/me"))
            .header("host", "agents.example.com");
        request.header("x-forwarded-host", forwarded)
    };
    assert_eq!(me("agents.example.com").await.status(), 401);
    assert_eq!(me("engine.example.com").await.status(), 400);

    // A partner's own proxy may name the partner's host.
    let partner = app.get("https://engine.example.com/client/v1/stats");
    let partner = partner.header("host", "engine.example.com");
    let partner = partner.header("x-forwarded-host", "api.partner.example");
    assert_eq!(partner.await.status(), 401);
}

#[laravel::test(app = with_site)]
async fn a_session_that_opens_nothing_is_taken_away(app: Application) -> laravel::Result<()> {
    let agency = agency(None, "Root").await?;
    let ada = user(agency, "ada@example.com", "admin").await?;
    let me = signed_in(&app, ada, app.get(format!("{SITE}/retail/v1/me"))).await;
    assert_eq!(me.await.status(), 200);

    db::query!("UPDATE own_portal.retail_agencies SET status = 'suspended' WHERE id = {agency}")
        .update()
        .await?;
    let me = signed_in(&app, ada, app.get(format!("{SITE}/retail/v1/me")))
        .await
        .await;
    assert_eq!(me.status(), 401);
    assert!(me.header("set-cookie").unwrap().contains("Max-Age=0"));
    Ok(())
}

#[laravel::test(app = with_site)]
async fn an_agency_keeps_its_last_admin(app: Application) -> laravel::Result<()> {
    let root = agency(None, "Root").await?;
    let below = agency(Some(root), "Below").await?;
    let ada = user(root, "ada@example.com", "admin").await?;
    let only = user(below, "bob@example.com", "admin").await?;
    let address = format!("{SITE}/retail/v1/users/{only}");
    for change in [
        json!({"role": "viewer"}),
        json!({"status": "disabled", "full_name": "Changed"}),
    ] {
        let refused = signed_in(&app, ada, app.put(&address).json(change)).await.await;
        assert_eq!(refused.status(), 409);
        let message = json!("the agency must keep at least one active admin");
        assert_eq!(error(&refused)["message"], message);
    }
    let name = db::query!("SELECT full_name FROM own_portal.retail_users WHERE id = {only}")
        .scalar::<String>()
        .await?;
    assert_eq!(name.as_deref(), Some("Somebody"));

    user(below, "eve@example.com", "admin").await?;
    let changed = signed_in(&app, ada, app.put(&address).json(json!({"role": "viewer"}))).await;
    assert_eq!(changed.await.status(), 200);
    Ok(())
}

/// The limit of a linked root is the client's, which is in USD. When the client is suspended and comes back, its
/// agency does too, unless somebody has decided about the agency meanwhile.
#[laravel::test(app = with_site)]
async fn an_agency_with_a_client_is_not_only_the_agencys(app: Application) -> laravel::Result<()> {
    let root = agency(None, "Root").await?;
    let below = agency(Some(root), "Below").await?;
    let ada = user(root, "ada@example.com", "admin").await?;
    let client =
        db::query!("INSERT INTO own_portal.clients (organization_id, name) VALUES (1, 'Partner') RETURNING id")
            .insert_returning_id()
            .await?;
    db::query!(
        "INSERT INTO own_portal.client_retail_links (client_id, agency_id, credit_source, agency_suspended_by_client)
         VALUES ({client}, {below}, 'retail_ledger', TRUE)"
    )
    .insert()
    .await?;

    let rates = FxTable::new([("USD", 1.0), ("EUR", 0.9)]);
    let search = app.resolve::<SearchService>().await;
    search.change(|setup| setup.fx = Arc::new(rates));

    let address = format!("{SITE}/retail/v1/agencies/{below}");
    let refused = signed_in(&app, ada, app.put(&address).json(json!({"credit_currency": "EUR"})))
        .await
        .await;
    assert_eq!(refused.status(), 409);
    assert_eq!(error(&refused)["details"]["reason"], json!("agency_linked_to_client"));

    let is_marked = async || {
        db::query!("SELECT agency_suspended_by_client FROM own_portal.client_retail_links WHERE agency_id = {below}")
            .scalar::<bool>()
            .await
    };
    for (status, stays) in [("active", true), ("suspended", false)] {
        let changed = signed_in(&app, ada, app.put(&address).json(json!({"status": status})))
            .await
            .await;
        assert_eq!(changed.status(), 200, "{}", changed.text());
        assert_eq!(is_marked().await?, Some(stays), "{status}");
    }
    Ok(())
}

#[laravel::test(app = with_site)]
async fn a_payment_of_nothing_is_none(app: Application) -> laravel::Result<()> {
    let root = agency(None, "Root").await?;
    let below = agency(Some(root), "Below").await?;
    let ada = user(root, "ada@example.com", "admin").await?;
    let address = format!("{SITE}/retail/v1/agencies/{below}/payments");
    for amount in [0.004, 0.0, -1.0, 1_000_000_000.01] {
        let refused = signed_in(&app, ada, app.post(&address).json(json!({"amount": amount})))
            .await
            .await;
        assert_eq!(refused.status(), 400, "{amount}");
        assert_eq!(error(&refused)["field"], json!("amount"));
    }
    let paid = signed_in(&app, ada, app.post(&address).json(json!({"amount": 0.005})))
        .await
        .await;
    assert_eq!(paid.status(), 201);
    assert_eq!(body(&paid)["amount"], json!(-0.01));
    Ok(())
}

#[laravel::test(app = with_site)]
async fn a_long_ledger_is_whole_or_refused(app: Application) -> laravel::Result<()> {
    let root = agency(None, "Root").await?;
    let ada = user(root, "ada@example.com", "admin").await?;
    let address = format!("{SITE}/retail/v1/agencies/{root}/ledger/export");
    write_ledger(root, 1..=20_000).await?;
    let whole = signed_in(&app, ada, app.get(&address)).await.await;
    assert_eq!(whole.status(), 200);
    let file = whole.text();
    let notes: Vec<_> = file.lines().skip(1).map(|row| row.split(',').nth(5).unwrap()).collect();
    assert_eq!((notes.len(), notes[0], notes[19_999]), (20_000, "row 1", "row 20000"));

    write_ledger(root, 20_001..=20_001).await?;
    let refused = signed_in(&app, ada, app.get(&address)).await.await;
    assert_eq!(refused.status(), 400);
    assert_eq!(error(&refused)["code"], json!("invalid_request"));
    Ok(())
}

/// The bookings of the agency's client count as much as its own.
#[laravel::test(app = with_site)]
async fn a_long_report_is_whole_or_refused(app: Application) -> laravel::Result<()> {
    let root = agency(None, "Root").await?;
    let ada = user(root, "ada@example.com", "admin").await?;
    let client = db::query!(
        "INSERT INTO own_portal.clients (organization_id, name, api_key) VALUES (1, 'Partner', 'key-1') RETURNING id"
    );
    let client = client.insert_returning_id().await?;
    db::query!(
        "INSERT INTO own_portal.client_retail_links (client_id, agency_id, credit_source)
         VALUES ({client}, {root}, 'retail_ledger')"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO own_portal.retail_bookings (agency_id, user_id, status, property_id, hotel_name, checkin, checkout,
             nights, adults, guest_first_name, guest_last_name, guest_email, currency, net_total, sale_total, chain,
             supplier_total, supplier_currency, refundability, payment_method)
         VALUES ({root}, {ada}, 'confirmed', 'made-up', 'Hotel', '2027-06-01', '2027-06-04', 3, 2, 'Jane', 'Doe',
             'jane@guest.example', 'USD', 90, 100, '[]', 80, 'USD', 'refundable', 'credit')"
    )
    .insert()
    .await?;
    let write = async |first: i32, last: i32| {
        db::query!(
            "INSERT INTO own_portal.bookings (booking_id, itinerary_id, client_id, property_id, checkin_date,
                 checkout_date, status, total_amount, currency, customer_first_name, customer_last_name, customer_email)
             SELECT 'ABD-BKG-' || n, n::text, 'key-1', 'made-up', '2027-06-01', '2027-06-04', 'CONFIRMED', 80, 'USD',
                 'Jane', 'Doe', 'jane@guest.example'
             FROM generate_series({first}::int, {last}::int) AS n"
        )
        .insert()
        .await
    };

    let address = format!("{SITE}/retail/v1/reports/bookings");
    write(1, 19_999).await?;
    let whole = signed_in(&app, ada, app.get(&address)).await.await;
    assert_eq!(whole.status(), 200, "{}", whole.text());
    let file = whole.text();
    let channels = file.lines().skip(1).map(|row| row.rsplit(',').next().unwrap());
    let of_client = channels.clone().filter(|channel| *channel == "api").count();
    assert_eq!((channels.count(), of_client), (20_000, 19_999));

    write(20_000, 20_000).await?;
    let refused = signed_in(&app, ada, app.get(&address)).await.await;
    assert_eq!(refused.status(), 400);
    Ok(())
}

/// One row a second, each with its number in the note.
async fn write_ledger(agency_id: i64, numbers: RangeInclusive<i32>) -> laravel::Result<()> {
    let (first, last) = numbers.into_inner();
    db::query!(
        "INSERT INTO own_portal.retail_ledger (agency_id, kind, amount, currency, note, created_by, created_at)
         SELECT {agency_id}, 'adjustment', 1, 'USD', 'row ' || n, 'test', '2026-12-01'::timestamptz + make_interval(secs => n)
         FROM generate_series({first}::int, {last}::int) AS n"
    )
    .insert()
    .await?;
    Ok(())
}

async fn signed_in(app: &Application, user_id: i64, request: TestRequest) -> TestRequest {
    let expires = Timestamp::now() + SignedDuration::from_hours(1);
    let session = app.resolve::<Retail>().await.seal(user_id, expires);
    request.header("cookie", format!("abeds_retail_session={session}"))
}

fn body(response: &TestResponse) -> Value {
    serde_json::from_str(&response.text()).unwrap()
}

fn error(response: &TestResponse) -> Value {
    body(response)["error"].take()
}

async fn agency(parent_id: Option<i64>, name: &str) -> laravel::Result<i64> {
    let new = abeds_db::retail_agencies::NewAgency {
        organization_id: 1,
        parent_id,
        name: name.to_owned(),
        contact_email: String::new(),
        contact_phone: String::new(),
        default_language: "en".to_owned(),
        default_currency: "USD".to_owned(),
        commission_percent: Some(5.0),
        country_code: None,
        card_commission_mode: "deduct_at_payment".to_owned(),
        credit_limit: 0.0,
        credit_currency: "USD".to_owned(),
    };
    db::transaction(async |tx| abeds_db::retail_agencies::create(tx, &new, "test").await).await
}

async fn user(agency_id: i64, email: &str, role: &str) -> laravel::Result<i64> {
    let new = abeds_db::retail_users::NewUser {
        email: email.to_owned(),
        full_name: "Somebody".to_owned(),
        password_hash: password::make("a good password").await?,
        role: role.to_owned(),
        language: None,
    };
    db::transaction(async |tx| abeds_db::retail_users::create(tx, agency_id, &new, "test").await).await
}
