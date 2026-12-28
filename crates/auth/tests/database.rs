//! Sign-in against the real schema. Needs the test database: see `parity/test-db`.

use std::collections::HashMap;
use std::fs::File;
use std::path::Path;
use std::sync::Arc;

use abeds_auth::accounts::{AccountChange, Accounts};
use abeds_auth::internal::{self, Operator, authorize};
use abeds_auth::portal::{self, Portal, PortalPrincipal, Role, UserRecord};
use abeds_auth::retail::{Permission, Retail};
use abeds_auth::session::SessionKey;
use abeds_auth::throttle::SignInRefused;
use abeds_auth::{Client, Clients, Mode, Modules, Principal, Refusal, Secret};
use abeds_foundation::error::ApiError;
use abeds_foundation::seal::Sealer;
use flate2::read::GzDecoder;
use http::header::{AUTHORIZATION, COOKIE};
use http::{HeaderMap, HeaderName, HeaderValue, Uri};
use jiff::{SignedDuration, Timestamp};
use laravel::Application;
use laravel::db;
use serde_json::Value;

const DATABASE: &str = "postgres://postgres@127.0.0.1:5435/abeds_test";
const SECRET: &str = "synthetic-session-secret";
/// "pw" with one round, so that a test does not spend its time deriving keys.
const CHEAP_HASH: &str = "pbkdf2-sha256$1$c3ludGhldGljLXNhbHQ$WBsuv2buvkl86ICumElfMyn8WV9up77AFMGxJNoLVx8";

fn app() -> Application {
    Application::configure()
        .with_migrations(abeds_db::migrations())
        .with_schema(abeds_db::schema())
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", DATABASE)
        .refresh_database()
        .create()
}

#[laravel::test(app = app)]
async fn the_portal_guard_answers_like_the_go_service() -> laravel::Result<()> {
    create_portal_users().await?;
    let portal = portal();
    let now = Timestamp::now();

    for case in list(&golden("portal.json.gz")["guards"]) {
        let username = text(&case["username"]);
        let mut headers: HeaderMap = case["headers"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(name, value)| (name.parse::<HeaderName>().unwrap(), text(value).parse().unwrap()))
            .collect();
        if !username.is_empty() {
            headers.insert(COOKIE, session_cookie(username, None, now));
        }
        let uri: Uri = text(&case["target"]).parse()?;

        let refused = portal.authorize(&headers, &uri, now).await.err();
        let (status, location, body) = answer(refused.as_ref());
        let golden = &case["answer"];
        assert_eq!(golden["status"], status, "{case}");
        assert_eq!(golden.get("location").map(text), location.as_deref(), "{case}");
        assert_eq!(golden.get("body").map(text), body.as_deref(), "{case}");
    }
    Ok(())
}

#[laravel::test(app = app)]
async fn the_internal_guard_answers_like_the_go_service() -> laravel::Result<()> {
    create_portal_users().await?;
    let portal = portal();
    let now = Timestamp::now();

    let mut tokens = HashMap::new();
    for case in list(&golden("internal.json.gz")) {
        db::query!("DELETE FROM own_portal.organization_modules WHERE organization_id = 1")
            .delete()
            .await?;
        for module in list(&case["modules"]).iter().map(text) {
            db::query!("INSERT INTO own_portal.organization_modules (organization_id, module) VALUES (1, {module})")
                .update()
                .await?;
        }

        let (who, scope) = (text(&case["who"]), text(&case["scope"]));
        let mut headers = HeaderMap::new();
        if who.starts_with("token") {
            let key = (who.to_owned(), scope.to_owned());
            if !tokens.contains_key(&key) {
                tokens.insert(key.clone(), bearer(who, scope, now).await?);
            }
            headers.insert(AUTHORIZATION, tokens[&key].parse()?);
        } else if who != "nobody" {
            let (username, organization) = who.split_once('@').unwrap_or((who, "0"));
            headers.insert(COOKIE, session_cookie(username, organization.parse().ok(), now));
        }

        let result = authorize(&portal, &headers, text(&case["need"]), scope, now).await;
        let golden = &case["answer"];
        match result {
            Ok(principal) => {
                assert_eq!(golden["status"], 200, "{case}");
                assert_eq!(principal.organization_id().unwrap_or(0), case["organization"], "{case}");
                assert_eq!(principal.mode(), Mode::Live);
                match principal {
                    Principal::Portal(_) => assert_eq!(principal.commerce_tenant(), case["tenant"]),
                    _ => assert!(principal.commerce_tenant().starts_with("internal-token:")),
                }
            }
            Err(error) => {
                assert_eq!(golden["status"], error.code.status(), "{case}");
                assert_eq!(text(&golden["body"]), body(&error), "{case}");
            }
        }
    }
    Ok(())
}

#[laravel::test(app = app)]
async fn using_a_token_is_recorded_and_its_text_is_not() -> laravel::Result<()> {
    allow_control_api().await?;
    let now = Timestamp::now();
    let scopes = [
        " b:read".to_owned(),
        "a:read".to_owned(),
        String::new(),
        "a:read".to_owned(),
    ];
    let (token, stored) = internal::mint(1, " CI ", &scopes, None).await?;
    assert_eq!(stored.display_name, "CI");
    assert_eq!(stored.scopes, ["a:read", "b:read"]);

    let holder = internal::verify(token.expose(), now).await?.unwrap();
    assert_eq!(holder.id, stored.id);
    assert!(holder.has_scope("a:read") && !holder.has_scope("a"));

    let used: bool =
        db::query!("SELECT last_used_at IS NOT NULL FROM own_portal.internal_api_tokens WHERE id = {stored.id}")
            .scalar()
            .await?
            .unwrap();
    assert!(used);

    let past = now - SignedDuration::from_secs(1);
    assert!(internal::mint(1, "CI", &scopes, Some(past)).await.is_err());
    assert!(internal::mint(1, " ", &scopes, None).await.is_err());
    assert!(internal::mint(0, "CI", &scopes, None).await.is_err());
    Ok(())
}

#[laravel::test(app = app)]
async fn configured_users_seed_an_empty_portal_once() -> laravel::Result<()> {
    let slugs = abeds_db::organizations::ids_by_slug().await?;
    let portal = portal();
    let now = Timestamp::now();
    assert!(matches!(portal.require_enabled().await, Err(Refusal::Disabled(_))));

    let unknown = UserRecord::parse_all("a:b:viewer:nowhere")?;
    assert!(portal::seed(&unknown, &slugs).await.is_err());

    let records = UserRecord::parse_all("Op.One:s3cret:operator,boss:pw:platform_owner")?;
    assert_eq!(portal::seed(&records, &slugs).await?, 2);
    assert_eq!(portal::seed(&records, &slugs).await?, 0);
    assert!(portal.require_enabled().await.is_ok());

    let user = portal.sign_in("1.2.3.4", " op.one ", "s3cret", now).await?.unwrap();
    assert_eq!(
        (user.role, user.organization_id),
        (Role::Operator, Some(slugs["abeds"]))
    );

    let cookie = portal.session_cookie(&HeaderMap::new(), &user);
    let headers = HeaderMap::from_iter([(COOKIE, cookie.split(';').next().unwrap().parse()?)]);
    assert_eq!(portal.principal(&headers, now).await.unwrap().username, "op.one");
    assert!(
        portal
            .principal(&headers, now + SignedDuration::from_hours(12))
            .await
            .is_none()
    );

    db::query!("UPDATE own_portal.portal_users SET status = 'disabled' WHERE username = 'Op.One'")
        .update()
        .await?;
    assert!(portal.principal(&headers, now).await.is_none());
    assert_eq!(
        portal.sign_in("1.2.3.4", "op.one", "s3cret", now).await?.unwrap_err(),
        SignInRefused::Credentials
    );
    Ok(())
}

#[laravel::test(app = app)]
async fn guessing_a_password_locks_the_address_out() -> laravel::Result<()> {
    create_portal_users().await?;
    let portal = portal();
    let now = Timestamp::now();
    for _ in 0..8 {
        let refused = portal.sign_in("1.2.3.4", "op", "wrong", now).await?.unwrap_err();
        assert_eq!(refused, SignInRefused::Credentials);
    }
    let refused = portal.sign_in("1.2.3.4", "op", "pw", now).await?.unwrap_err();
    assert_eq!(refused, SignInRefused::Throttled { retry_after: 901 });
    assert!(portal.sign_in("1.2.3.5", "op", "pw", now).await?.is_ok());
    Ok(())
}

#[laravel::test(app = app)]
async fn a_retail_user_stays_signed_in_while_every_agency_above_is_active() -> laravel::Result<()> {
    let hash = CHEAP_HASH;
    let root = create_agency("Root", None).await?;
    let branch = create_agency("Branch", Some(root)).await?;
    let id: i64 = db::query!(
        "INSERT INTO own_portal.retail_users (agency_id, email, full_name, password_hash, role)
         VALUES ({branch}, 'Ada@Example.com', 'Ada', {hash}, 'sales_agent') RETURNING id"
    )
    .scalar()
    .await?
    .unwrap();

    let retail = Retail::new(&SessionKey::new(SECRET), false);
    let now = Timestamp::now();
    let refused = retail.sign_in("a", "ada@example.com", "wrong", now).await?;
    assert_eq!(refused, Err(SignInRefused::Credentials));
    assert_eq!(retail.sign_in("a", " ADA@example.com ", "pw", now).await?, Ok(id));

    let cookie = retail.session_cookie(&HeaderMap::new(), id, now);
    let headers = HeaderMap::from_iter([(COOKIE, cookie.split(';').next().unwrap().parse()?)]);
    let user = retail.principal(&headers, now).await.unwrap();
    assert_eq!(user.user.agency_parent_id, Some(root));
    assert_eq!(
        (user.language(), user.actor().as_str()),
        ("en", "retail:Ada@Example.com")
    );
    assert!(user.can(Permission::Book) && !user.can(Permission::Cancel));
    assert!(user.user.last_login_at.is_some());

    // The portal's key signs differently, so its cookie means nothing here...
    let forged = SessionKey::new(SECRET).seal(&format!("{id}.{}", now.as_second() + 60));
    assert_eq!(retail.user_id(&forged, now), None);

    db::query!("UPDATE own_portal.retail_agencies SET status = 'suspended' WHERE id = {root}")
        .update()
        .await?;
    assert!(retail.principal(&headers, now).await.is_none());
    assert!(retail.sign_in("a", "ada@example.com", "pw", now).await?.is_err());
    Ok(())
}

#[laravel::test(app = app)]
async fn an_issued_key_stops_with_its_owner() -> laravel::Result<()> {
    create_portal_users().await?;
    let sealer = Sealer::new("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=")?;
    let (nonce, ciphertext) = sealer.seal_parts(b"issued-secret");
    db::query!(
        "INSERT INTO own_portal.api_credentials
             (organization_id, portal_user_id, name, api_key, mode, secret_ciphertext, secret_nonce)
         SELECT 1, id, 'Dev', 'abeds_test_pk_1', 'test', {ciphertext}, {nonce}
         FROM own_portal.portal_users WHERE username = 'dev'"
    )
    .update()
    .await?;

    let clients = Clients::new([Client {
        key: "configured".to_owned(),
        secret: Secret::new("s"),
        mode: Mode::Live,
        name: "Configured".to_owned(),
        modules: Modules::default(),
        organization_id: 1,
    }]);
    clients.reload_issued(&sealer).await?;
    let issued = clients.find("abeds_test_pk_1").unwrap();
    assert_eq!((issued.secret.expose(), issued.mode), ("issued-secret", Mode::Test));

    db::query!("UPDATE own_portal.portal_users SET status = 'disabled' WHERE username = 'dev'")
        .update()
        .await?;
    clients.reload_issued(&sealer).await?;
    assert!(clients.find("abeds_test_pk_1").is_none());
    assert!(clients.find("configured").is_some());
    Ok(())
}

/// Each of the two could count on the account that the other one takes away.
#[laravel::test(app = app)]
async fn somebody_can_always_sign_in() -> laravel::Result<()> {
    create_portal_users().await?;
    let sealer = Sealer::new("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=")?;
    let accounts = Accounts::new(Arc::new(Clients::new([])), sealer);
    let ids: Vec<(i64,)> = db::query!("SELECT id FROM own_portal.portal_users ORDER BY id")
        .select_as()
        .await?;
    let [first, second, others @ ..] = &ids[..] else {
        panic!("too few accounts")
    };
    let boss = platform_owner();
    let disabled = || AccountChange {
        status: Some("disabled".to_owned()),
        ..AccountChange::default()
    };
    for (id,) in others {
        accounts.delete(&boss, *id).await?;
    }

    let change = disabled();
    let (disabling, deleting) = tokio::join!(
        accounts.update(&boss, first.0, &change),
        accounts.delete(&boss, second.0)
    );
    assert!(disabling.is_ok() != deleting.is_ok(), "{disabling:?} {deleting:?}");
    let active: Vec<(i64,)> = db::query!("SELECT id FROM own_portal.portal_users WHERE status = 'active'")
        .select_as()
        .await?;
    let [(last,)] = active[..] else {
        panic!("{active:?} can sign in")
    };
    // The last one keeps its account when somebody tries again, and may still get another role.
    assert!(accounts.update(&boss, last, &disabled()).await.is_err());
    assert!(accounts.delete(&boss, last).await.is_err());
    let change = AccountChange {
        role: Some("viewer".to_owned()),
        ..AccountChange::default()
    };
    assert_eq!(accounts.update(&boss, last, &change).await?.role, "viewer");
    Ok(())
}

fn platform_owner() -> Operator {
    Operator {
        name: "owner".to_owned(),
        organization_id: 1,
        has_chosen: true,
        caller: Principal::Portal(PortalPrincipal {
            username: "owner".to_owned(),
            role: Role::PlatformOwner,
            organization_id: None,
            selected_organization_id: Some(1),
            expires_at: Timestamp::now() + SignedDuration::from_hours(1),
        }),
    }
}

fn portal() -> Portal {
    Portal::new(SessionKey::new(SECRET), false)
}

fn session_cookie(username: &str, organization: Option<i64>, now: Timestamp) -> HeaderValue {
    let user = PortalPrincipal {
        username: username.to_owned(),
        role: Role::Viewer,
        organization_id: None,
        selected_organization_id: organization.filter(|id| *id != 0),
        expires_at: now + SignedDuration::from_hours(1),
    };
    let cookie = portal().session_cookie(&HeaderMap::new(), &user);
    cookie.split(';').next().unwrap().parse().unwrap()
}

async fn create_portal_users() -> laravel::Result<()> {
    let hash = CHEAP_HASH;
    for (username, role, organization) in [
        ("op", "operator", Some(1_i64)),
        ("view.er", "viewer", Some(1)),
        ("owner", "platform_owner", None),
        ("dev", "developer", Some(1)),
    ] {
        db::query!(
            "INSERT INTO own_portal.portal_users (username, password_hash, role, organization_id)
             VALUES ({username}, {hash}, {role}, {organization})"
        )
        .update()
        .await?;
    }
    Ok(())
}

async fn create_agency(name: &str, parent: Option<i64>) -> laravel::Result<i64> {
    let id: i64 = db::query!(
        "INSERT INTO own_portal.retail_agencies (organization_id, parent_id, name, commission_percent)
         VALUES (1, {parent}, {name}, 5) RETURNING id"
    )
    .scalar()
    .await?
    .unwrap();
    db::query!(
        "INSERT INTO own_portal.retail_agency_closure (ancestor_id, descendant_id, depth)
         SELECT {id}, {id}, 0
         UNION ALL
         SELECT ancestor_id, {id}, depth + 1 FROM own_portal.retail_agency_closure WHERE descendant_id = {parent}"
    )
    .update()
    .await?;
    Ok(id)
}

async fn allow_control_api() -> laravel::Result<()> {
    db::query!(
        "INSERT INTO own_portal.organization_modules (organization_id, module) VALUES (1, 'control_api')
         ON CONFLICT DO NOTHING"
    )
    .update()
    .await?;
    Ok(())
}

/// The `Authorization` header of one of the recorded token cases.
async fn bearer(who: &str, scope: &str, now: Timestamp) -> laravel::Result<String> {
    let mut scopes = vec!["other:read".to_owned()];
    if who != "token" {
        scopes.push(scope.to_owned());
    }
    let (token, stored) = internal::mint(1, "CI", &scopes, None).await?;
    let (id, token) = (stored.id, token.expose());
    let past = now - SignedDuration::from_hours(1);
    match who {
        "token expired" => {
            db::query!("UPDATE own_portal.internal_api_tokens SET expires_at = {past} WHERE id = {id}")
                .update()
                .await?;
        }
        "token revoked" => {
            db::query!("UPDATE own_portal.internal_api_tokens SET revoked_at = {past} WHERE id = {id}")
                .update()
                .await?;
        }
        "token unknown" => {
            db::query!("DELETE FROM own_portal.internal_api_tokens WHERE id = {id}")
                .delete()
                .await?;
        }
        _ => {}
    }
    Ok(match who {
        "token lower scheme" => format!(" bearer {token} "),
        "token two words" => format!("Bearer {token} x"),
        "token no prefix" => format!("Bearer {}", token.trim_start_matches("abeds_int_")),
        _ => format!("Bearer {token}"),
    })
}

fn answer(refused: Option<&Refusal>) -> (u16, Option<String>, Option<String>) {
    match refused {
        None => (200, None, None),
        Some(Refusal::Denied(error)) => (error.code.status(), None, Some(body(error))),
        Some(Refusal::Disabled(error)) => (503, None, Some(body(error))),
        Some(Refusal::Redirect(path)) => (303, Some(path.clone()), None),
    }
}

fn body(error: &ApiError) -> String {
    String::from_utf8(error.to_body()).unwrap()
}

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
