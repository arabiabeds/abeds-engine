//! What Stripe is asked, and what is made of its answers.

mod exchange;

use abeds_payments::{Capture, Change, Error, Gateway as _, NewHold, NotSigned, Status, Stripe};
use exchange::{app, called, calls, hmac, provider, signed};
use jiff::{SignedDuration, Timestamp};
use laravel::Application;
use serde_json::json;

fn stripe() -> Stripe {
    Stripe {
        secret_key: "sk_test".into(),
        publishable_key: "pk_test".into(),
        webhook_secret: "whsec".into(),
    }
}

/// What it answers to anything but a request that wants the payment method whole: only the id of it.
const HELD: &str = r#"{"id":"pi_1","status":"requires_capture","amount":23200,"payment_method":"pm_1"}"#;
const TAKEN: &str = r#"{"id":"pi_1","status":"succeeded","amount":23200,"payment_method":"pm_1"}"#;

#[laravel::test(app = app)]
async fn money_is_held_by_hand_and_the_browser_gets_the_secret(_app: Application) {
    let provider = provider(&[(
        "POST /v1/payment_intents",
        200,
        r#"{"id":"pi_1","status":"requires_payment_method","amount":23200,"client_secret":"pi_1_secret","payment_method":null}"#,
    )]);
    let hold = NewHold {
        amount: 23200,
        currency: "USD",
        description: "ArabiaBeds Hotel".into(),
        metadata: vec![("payment_session", "ps_1".into()), ("part", "1".into())],
        key: "ps_1-auth-1".into(),
    };
    let card = stripe().open(&hold).await.unwrap();
    assert_eq!((&*card.id, &*card.client_secret), ("pi_1", "pi_1_secret"));
    assert_eq!(card.status, Status::RequiresPaymentMethod);

    let sent = provider.sent();
    let request = &sent[0];
    assert_eq!(request.header("idempotency-key"), Some("ps_1-auth-1"));
    // "sk_test:" in base64: the key is the name, and there is no password.
    assert_eq!(request.header("authorization"), Some("Basic c2tfdGVzdDo="));
    let body = String::from_utf8(request.body().to_vec()).unwrap();
    let mut fields: Vec<_> = url::form_urlencoded::parse(body.as_bytes()).into_owned().collect();
    fields.sort();
    let fields: Vec<_> = fields.iter().map(|(name, value)| format!("{name}={value}")).collect();
    assert_eq!(
        fields,
        [
            "amount=23200",
            "capture_method=manual",
            "currency=usd",
            "description=ArabiaBeds Hotel",
            "metadata[part]=1",
            "metadata[payment_session]=ps_1",
            "payment_method_types[]=card",
        ]
    );
}

#[laravel::test(app = app)]
async fn a_held_card_is_read_with_its_brand(_app: Application) {
    let provider = provider(&[(
        "GET /v1/payment_intents/pi_1",
        200,
        r#"{"id":"pi_1","status":"requires_capture","amount":23200,"client_secret":"secret",
            "payment_method":{"card":{"brand":"visa","last4":"4242"}}}"#,
    )]);
    let card = stripe().find("pi_1").await.unwrap();
    assert!(card.is_good());
    assert_eq!((&*card.brand, &*card.last4, card.amount), ("visa", "4242", 23200));
    assert_eq!(card.client_secret, "", "only the browser that opened it gets it");
    assert!(provider.sent()[0].url().ends_with("?expand%5B%5D=payment_method"));
}

#[laravel::test(app = app)]
async fn a_capture_counts_although_the_card_is_only_named_in_it(_app: Application) {
    let provider = provider(&[("POST /v1/payment_intents/pi_1/capture", 200, TAKEN)]);
    let capture = stripe().capture("pi_1", 23200, "ps_1-capture-1").await.unwrap();
    assert!(matches!(capture, Capture::Taken(card) if card.amount == 23200));
    let sent = provider.sent();
    assert_eq!(sent[0].body(), b"amount_to_capture=23200");
    assert_eq!(sent[0].header("idempotency-key"), Some("ps_1-capture-1"));
}

#[laravel::test(app = app)]
async fn what_became_of_a_capture_depends_on_the_payment(_app: Application) {
    for (status, answer) in [
        ("succeeded", "taken"),
        ("processing", "pending"),
        ("requires_capture", "refused, held"),
        ("canceled", "refused"),
    ] {
        let body = json!({ "id": "pi_1", "status": status, "amount": 100 }).to_string();
        let _provider = provider(&[("GET /v1/payment_intents/pi_1", 200, body.leak())]);
        let outcome = match stripe().captured("pi_1").await.unwrap() {
            Capture::Taken(_) => "taken",
            Capture::Pending => "pending",
            Capture::Refused { is_held: true, .. } => "refused, held",
            Capture::Refused { .. } => "refused",
        };
        assert_eq!(outcome, answer, "{status}");
    }
}

#[laravel::test(app = app)]
async fn a_lost_answer_to_a_capture_is_looked_up(_app: Application) {
    let answers = |standing| {
        provider(&[
            ("POST /v1/payment_intents/pi_1/capture", 500, ""),
            ("GET /v1/payment_intents/pi_1", 200, standing),
        ])
    };
    let provider = answers(TAKEN);
    let capture = stripe().capture("pi_1", 23200, "key").await.unwrap();
    assert!(matches!(capture, Capture::Taken(_)));
    drop(provider);

    let _provider = answers(HELD);
    let capture = stripe().capture("pi_1", 23200, "key").await;
    assert!(matches!(capture, Err(Error::Failed(_))), "{capture:?}");
}

#[laravel::test(app = app)]
async fn only_a_mistake_about_the_card_is_a_decline(_app: Application) {
    for (status, body, is_declined) in [
        (
            400,
            r#"{"error":{"type":"card_error","code":"card_declined","message":"Your card was declined."}}"#,
            true,
        ),
        (
            402,
            r#"{"error":{"type":"other","message":"Your card was declined."}}"#,
            true,
        ),
        (
            400,
            r#"{"error":{"type":"invalid_request_error","code":"amount_too_small","message":"Too small"}}"#,
            false,
        ),
        (500, "<html>", false),
        (200, "<html>", false),
    ] {
        let _provider = provider(&[("GET /v1/payment_intents/pi_1", status, body)]);
        match stripe().find("pi_1").await.unwrap_err() {
            Error::Declined(decline) => {
                assert!(is_declined, "{body}");
                assert_eq!(decline.message, "Your card was declined.");
            }
            Error::Failed(_) => assert!(!is_declined, "{body}"),
        }
    }
}

#[laravel::test(app = app)]
async fn freeing_what_is_free_already_is_no_mistake(_app: Application) {
    const CANCEL: &str = "POST /v1/payment_intents/pi_1/cancel";
    const FIND: &str = "GET /v1/payment_intents/pi_1";
    const NOT_POSSIBLE: &str = r#"{"error":{"type":"invalid_request_error","message":"no"}}"#;
    const CANCELED: &str = r#"{"id":"pi_1","status":"canceled"}"#;
    let freed = provider(&[(CANCEL, 200, CANCELED)]);
    assert!(stripe().release("pi_1", "key").await.is_ok());
    assert_eq!(calls(&freed), [CANCEL]);
    drop(freed);

    let free_already = provider(&[(CANCEL, 400, NOT_POSSIBLE), (FIND, 200, CANCELED)]);
    assert!(stripe().release("pi_1", "key").await.is_ok());
    drop(free_already);

    let _taken = provider(&[(CANCEL, 400, NOT_POSSIBLE), (FIND, 200, TAKEN)]);
    assert!(stripe().release("pi_1", "key").await.is_err());
}

#[laravel::test(app = app)]
async fn a_refund_names_the_payment_and_the_amount(_app: Application) {
    let provider = provider(&[(
        "POST /v1/refunds",
        200,
        r#"{"id":"re_1","status":"succeeded","amount":500}"#,
    )]);
    stripe().refund("pi_1", 500, "refund-7-1").await.unwrap();
    let sent = provider.sent();
    assert_eq!(called(&sent[0]), "POST /v1/refunds");
    assert_eq!(sent[0].body(), b"payment_intent=pi_1&amount=500");
    assert_eq!(sent[0].header("idempotency-key"), Some("refund-7-1"));
}

#[test]
fn a_notice_counts_only_with_a_fresh_signature() {
    let now = Timestamp::now();
    let body = r#"{"id":"evt_1","type":"payment_intent.succeeded",
        "data":{"object":{"id":"pi_1","object":"payment_intent","status":"succeeded","amount_received":23200}}}"#;
    let header = |at: Timestamp, secret: &str| {
        let at = at.as_second();
        format!("t={at},v1=00ff,v1={}", hmac(secret, &format!("{at}.{body}")))
    };
    let read = |header: &str| stripe().notice(&signed("stripe-signature", header), body.as_bytes(), now);

    let notice = read(&header(now, "whsec")).unwrap();
    assert_eq!((&*notice.id, &*notice.card), ("evt_1", "pi_1"));
    assert_eq!(notice.change, Some(Change::Captured(23200)));

    let old = now - SignedDuration::from_secs(301);
    for wrong in [
        header(now, "another"),
        header(old, "whsec"),
        header(now + SignedDuration::from_secs(301), "whsec"),
        header(now, "whsec").replace("t=", "t=1"),
        header(now, "whsec").split(",v1").next().unwrap().to_owned(),
        String::new(),
    ] {
        assert_eq!(read(&wrong), Err(NotSigned), "{wrong}");
    }
    let without_secret = Stripe {
        webhook_secret: String::new(),
        ..stripe()
    };
    let headers = signed("stripe-signature", &header(now, ""));
    assert_eq!(without_secret.notice(&headers, body.as_bytes(), now), Err(NotSigned));
}

#[test]
fn a_notice_about_something_else_names_no_card() {
    let now = Timestamp::now();
    let read = |object: &str, status: &str| {
        let object = json!({ "id": "x_1", "object": object, "status": status });
        let body = json!({ "id": "evt_1", "type": "any", "data": { "object": object } }).to_string();
        let at = now.as_second();
        let signature = format!("t={at},v1={}", hmac("whsec", &format!("{at}.{body}")));
        let headers = signed("stripe-signature", &signature);
        let notice = stripe().notice(&headers, body.as_bytes(), now).unwrap();
        (notice.card, notice.change)
    };
    assert_eq!(read("charge", "succeeded"), (String::new(), None));
    assert_eq!(
        read("payment_intent", "canceled"),
        ("x_1".to_owned(), Some(Change::Became(Status::Canceled)))
    );
    assert_eq!(read("payment_intent", "something new"), ("x_1".to_owned(), None));
}
