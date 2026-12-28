//! What Checkout.com is asked, and what is made of its answers. The answers follow its published examples.

mod exchange;

use abeds_payments::{
    ByToken as _, Capture, Card, Change, Checkout, Decline, Environment, Error, Gateway as _, NewHold,
};
use abeds_payments::{NotSigned, Status, Token};
use exchange::{app, calls, hmac, provider, signed};
use jiff::{SignedDuration, Timestamp};
use laravel::Application;
use serde_json::{Value, json};

const FIND: &str = "GET /payments/pay_1";
const ACTIONS: &str = "GET /payments/pay_1/actions";
const CAPTURE: &str = "POST /payments/pay_1/captures";
const VOID: &str = "POST /payments/pay_1/voids";
const HOLD: &str = "POST /payments";

const HELD: &str = r#"{"id":"pay_1","status":"Authorized","amount":23200,"source":{"scheme":"Visa","last4":"4242"}}"#;
const TAKEN: &str = r#"{"id":"pay_1","status":"Captured","amount":23200}"#;

fn checkout() -> Checkout {
    Checkout {
        secret_key: "sk_sbox_test".into(),
        public_key: "pk_sbox_test".into(),
        channel: "pc_test".into(),
        webhook_secret: "whsec".into(),
        environment: Environment::Sandbox,
    }
}

fn new_hold() -> NewHold<'static> {
    NewHold {
        amount: 23200,
        currency: "USD",
        description: "ArabiaBeds retail booking".into(),
        metadata: vec![("payment_session", "ps_1".into())],
        key: "ps_1-pay-1".into(),
    }
}

async fn hold() -> abeds_payments::Result<Card> {
    let token = Token {
        token: "tok_abc",
        reference: "ckoref_ps_1-auth-1",
        payer: "A Agent",
        success_url: "https://retail.test/checkout?pay=ok".into(),
        failure_url: "https://retail.test/checkout?pay=failed".into(),
    };
    checkout().hold(&new_hold(), &token).await
}

fn declined(result: abeds_payments::Result<Card>) -> Decline {
    match result {
        Err(Error::Declined(decline)) => decline,
        other => panic!("it is no decline: {other:?}"),
    }
}

fn decline(message: &str, code: &str) -> Decline {
    Decline {
        message: message.into(),
        code: code.into(),
        is_flagged: false,
    }
}

#[laravel::test(app = app)]
async fn opening_a_payment_asks_nobody(_app: Application) {
    let provider = provider(&[]);
    let card = checkout().open(&new_hold()).await.unwrap();
    assert_eq!(
        (&*card.id, card.status),
        ("ckoref_ps_1-pay-1", Status::RequiresPaymentMethod)
    );
    assert_eq!(
        checkout().find(&card.id).await.unwrap().status,
        Status::RequiresPaymentMethod
    );
    checkout().release(&card.id, "key").await.unwrap();
    assert!(calls(&provider).is_empty());
}

#[laravel::test(app = app)]
async fn money_is_held_with_the_token_and_the_bank_may_ask(_app: Application) {
    let provider = provider(&[(HOLD, 201, HELD)]);
    let card = hold().await.unwrap();
    assert!(card.is_good());
    assert_eq!((&*card.id, &*card.brand, &*card.last4), ("pay_1", "visa", "4242"));

    let sent = provider.sent();
    assert_eq!(sent[0].url(), "https://api.sandbox.checkout.com/payments");
    assert_eq!(sent[0].header("authorization"), Some("Bearer sk_sbox_test"));
    assert_eq!(sent[0].header("cko-idempotency-key"), Some("ps_1-pay-1"));
    assert_eq!(
        serde_json::from_slice::<Value>(sent[0].body()).unwrap(),
        json!({
            "source": { "type": "token", "token": "tok_abc" },
            "amount": 23200,
            "currency": "USD",
            "capture": false,
            "processing_channel_id": "pc_test",
            "3ds": { "enabled": true },
            "success_url": "https://retail.test/checkout?pay=ok",
            "failure_url": "https://retail.test/checkout?pay=failed",
            "payment_type": "Regular",
            "reference": "ckoref_ps_1-auth-1",
            "description": "ArabiaBeds retail booking",
            "metadata": { "payment_session": "ps_1" },
            "customer": { "name": "A Agent" },
        })
    );
}

#[laravel::test(app = app)]
async fn the_live_account_has_an_address_of_its_own(_app: Application) {
    let provider = provider(&[(FIND, 200, HELD)]);
    let live = Checkout {
        environment: Environment::Production,
        ..checkout()
    };
    live.find("pay_1").await.unwrap();
    assert_eq!(provider.sent()[0].url(), "https://api.checkout.com/payments/pay_1");
}

#[laravel::test(app = app)]
async fn the_browser_is_sent_to_the_bank_and_the_payment_is_read_afterwards(_app: Application) {
    let asked = provider(&[(
        HOLD,
        202,
        r#"{"id":"pay_1","status":"Pending","_links":{"redirect":{"href":"https://bank.test/ask"}}}"#,
    )]);
    let card = hold().await.unwrap();
    assert_eq!(
        (card.status, &*card.redirect_url),
        (Status::RequiresAction, "https://bank.test/ask")
    );
    drop(asked);

    for (body, status, refusal) in [
        (r#"{"id":"pay_1","status":"Pending"}"#, Status::RequiresAction, None),
        (HELD, Status::Held, None),
        (
            r#"{"id":"pay_1","status":"Declined","response_code":"20153","response_summary":"Authentication failed"}"#,
            Status::RequiresPaymentMethod,
            Some(decline("Authentication failed", "20153")),
        ),
        (
            r#"{"id":"pay_1","status":"Authorized","response_code":"10000","risk":{"flagged":true}}"#,
            Status::Held,
            Some(Decline {
                is_flagged: true,
                ..decline("flagged by the risk checks", "10000")
            }),
        ),
    ] {
        let _provider = provider(&[(FIND, 200, body)]);
        let card = checkout().find("pay_1").await.unwrap();
        assert_eq!((card.status, card.refusal), (status, refusal), "{body}");
    }
}

#[laravel::test(app = app)]
async fn a_refusal_says_why_whatever_the_status_of_the_answer(_app: Application) {
    const REFUSED: &str =
        r#"{"id":"pay_1","status":"Declined","response_code":"20051","response_summary":"Insufficient Funds"}"#;
    for (status, body, why) in [
        (201, REFUSED, decline("Insufficient Funds", "20051")),
        (422, REFUSED, decline("Insufficient Funds", "20051")),
        (
            201,
            r#"{"id":"pay_1","status":"Declined"}"#,
            decline("the card was not accepted", ""),
        ),
        (
            422,
            r#"{"error_type":"request_invalid","error_codes":["amount_invalid","card_expired"]}"#,
            decline("card expired", "card_expired"),
        ),
    ] {
        let _provider = provider(&[(HOLD, status, body)]);
        assert_eq!(declined(hold().await), why, "{status} {body}");
    }
}

#[laravel::test(app = app)]
async fn a_mistake_of_ours_is_no_refusal_of_the_card(_app: Application) {
    for (status, body) in [
        (
            422,
            r#"{"error_type":"request_invalid","error_codes":["processing_channel_id_invalid"]}"#,
        ),
        (400, r#"{"error_codes":["card_expired"]}"#),
        (401, ""),
        (200, "<html>"),
    ] {
        let _provider = provider(&[(HOLD, status, body)]);
        assert!(matches!(hold().await, Err(Error::Failed(_))), "{status} {body}");
    }
}

#[laravel::test(app = app)]
async fn money_on_a_card_the_risk_checks_warn_of_is_given_free_at_once(_app: Application) {
    const FLAGGED: &str = r#"{"id":"pay_1","status":"Authorized","response_code":"10000",
        "response_summary":"Approved","risk":{"flagged":true}}"#;
    let freed = provider(&[
        (HOLD, 201, FLAGGED),
        (FIND, 200, HELD),
        (VOID, 202, r#"{"action_id":"act_1"}"#),
    ]);
    let refusal = declined(hold().await);
    assert!(refusal.is_flagged);
    assert_eq!(refusal.message, "flagged by the risk checks (Approved)");
    assert_eq!(calls(&freed), [HOLD, FIND, VOID]);
    let sent = freed.sent();
    assert_eq!(sent[2].header("cko-idempotency-key"), Some("pay_1-void"));
    drop(sent);
    drop(freed);

    // Somebody has to look at it: the money is still held.
    let _provider = provider(&[(HOLD, 201, FLAGGED), (FIND, 200, HELD), (VOID, 500, "")]);
    assert!(matches!(hold().await, Err(Error::Failed(_))));
}

fn action(id: &str, kind: &str, approved: Option<bool>, code: &str) -> Value {
    json!({ "id": id, "type": kind, "amount": 23200, "approved": approved, "response_code": code,
        "response_summary": "why" })
}

fn text(value: Value) -> &'static str {
    value.to_string().leak()
}

fn told(capture: Capture) -> String {
    match capture {
        Capture::Taken(card) => format!("taken {}", card.amount),
        Capture::Pending => "pending".to_owned(),
        Capture::Refused { decline, is_held } => format!("refused {} {is_held}", decline.code),
    }
}

/// An accepted capture is no money yet. The payment or its action has to say so.
#[laravel::test(app = app)]
async fn an_accepted_capture_counts_once_the_payment_says_so(_app: Application) {
    let held = action("act_a", "Authorization", Some(true), "10000");
    let refused = |id| action(id, "Capture", Some(false), "20006");
    for (payment, actions, outcome) in [
        (TAKEN, json!([]), "taken 23200"),
        (
            r#"{"id":"pay_1","status":"Partially Captured","amount":23200,"balances":{"total_captured":5000}}"#,
            json!([]),
            "taken 5000",
        ),
        (
            HELD,
            json!([action("act_c", "Capture", Some(true), "10000"), held]),
            "taken 23200",
        ),
        (HELD, json!([held]), "pending"),
        (HELD, json!([action("act_c", "Capture", None, "")]), "pending"),
        (HELD, json!([refused("act_c"), held]), "refused 20006 true"),
        // An older attempt, of which the answer is known already.
        (HELD, json!([refused("act_b"), held]), "pending"),
        // Somebody captured it again by hand.
        (
            HELD,
            json!([refused("act_c"), action("act_d", "capture", Some(true), "10000")]),
            "taken 23200",
        ),
        (r#"{"id":"pay_1","status":"Voided"}"#, json!([]), "refused Voided false"),
        (
            r#"{"id":"pay_1","status":"Expired"}"#,
            json!([]),
            "refused Expired false",
        ),
        (
            r#"{"id":"pay_1","status":"Declined"}"#,
            json!([]),
            "refused Declined false",
        ),
        (r#"{"id":"pay_1","status":"Pending"}"#, json!([]), "pending"),
    ] {
        let accepted = provider(&[
            (CAPTURE, 202, r#"{"action_id":"act_c"}"#),
            (FIND, 200, payment),
            (ACTIONS, 200, text(actions.clone())),
        ]);
        let capture = checkout().capture("pay_1", 23200, "ps_1-capture-1").await.unwrap();
        assert_eq!(told(capture), outcome, "{payment} {actions}");
        let sent = accepted.sent();
        assert_eq!(sent[0].body(), br#"{"amount":23200}"#);
        assert_eq!(sent[0].header("cko-idempotency-key"), Some("ps_1-capture-1"));
    }
}

#[laravel::test(app = app)]
async fn a_capture_asked_about_later_can_be_any_of_them(_app: Application) {
    let actions = text(json!([action("act_b", "Capture", Some(false), "20006")]));
    let _provider = provider(&[(FIND, 200, HELD), (ACTIONS, 200, actions)]);
    assert_eq!(told(checkout().captured("pay_1").await.unwrap()), "refused 20006 true");
}

#[laravel::test(app = app)]
async fn a_capture_without_an_answer_is_looked_up_once(_app: Application) {
    let taken = provider(&[(CAPTURE, 502, "{}"), (FIND, 200, TAKEN)]);
    assert_eq!(
        told(checkout().capture("pay_1", 23200, "key").await.unwrap()),
        "taken 23200"
    );
    drop(taken);

    let held = provider(&[(CAPTURE, 502, "{}"), (FIND, 200, HELD), (ACTIONS, 200, "[]")]);
    let capture = checkout().capture("pay_1", 23200, "key").await;
    assert!(matches!(capture, Err(Error::Failed(_))), "{capture:?}");
    assert_eq!(calls(&held), [CAPTURE, FIND, ACTIONS]);
    drop(held);

    let _unreadable = provider(&[(CAPTURE, 202, r#"{"action_id":"act_c"}"#), (FIND, 500, "")]);
    assert_eq!(
        told(checkout().capture("pay_1", 23200, "key").await.unwrap()),
        "pending"
    );
}

#[laravel::test(app = app)]
async fn only_held_money_is_given_free(_app: Application) {
    for status in ["Pending", "Declined", "Voided", "Expired"] {
        let provider = provider(&[(FIND, 200, text(json!({ "id": "pay_1", "status": status })))]);
        checkout().release("pay_1", "key").await.unwrap();
        assert_eq!(calls(&provider), [FIND], "{status}");
    }
    let held = provider(&[(FIND, 200, HELD), (VOID, 202, "{}")]);
    checkout().release("pay_1", "ps_1-release-1").await.unwrap();
    assert_eq!(calls(&held), [FIND, VOID]);
    // Another card of the same payment may not have the same key.
    let key = held.sent()[1].header("cko-idempotency-key").map(str::to_owned);
    assert_eq!(key.as_deref(), Some("pay_1-void"));
    drop(held);

    let _taken = provider(&[(FIND, 200, TAKEN)]);
    assert!(checkout().release("pay_1", "key").await.is_err());
}

#[laravel::test(app = app)]
async fn a_refund_is_accepted_or_an_error(_app: Application) {
    const REFUND: &str = "POST /payments/pay_1/refunds";
    let accepted = provider(&[(REFUND, 202, r#"{"action_id":"act_r"}"#)]);
    checkout().refund("pay_1", 5000, "refund-7-1").await.unwrap();
    let sent = accepted.sent();
    assert_eq!(sent[0].body(), br#"{"amount":5000}"#);
    assert_eq!(sent[0].header("cko-idempotency-key"), Some("refund-7-1"));
    drop(sent);
    drop(accepted);

    let _refused = provider(&[(REFUND, 403, r#"{"error_type":"refund_not_allowed"}"#)]);
    let error = checkout().refund("pay_1", 5000, "key").await.unwrap_err();
    assert!(error.to_string().contains("refund_not_allowed"), "{error}");
}

fn read(event: &Value, now: Timestamp) -> Result<abeds_payments::Notice, NotSigned> {
    let body = event.to_string();
    let headers = signed("cko-signature", &hmac("whsec", &body));
    checkout().notice(&headers, body.as_bytes(), now)
}

#[test]
fn a_notice_says_what_became_of_the_payment() {
    let now = Timestamp::now();
    let refused = json!({ "id": "pay_1", "response_code": "20005", "response_summary": "Do Not Honour",
        "risk": { "flagged": true } });
    let do_not_honour = Decline {
        is_flagged: true,
        ..decline("Do Not Honour", "20005")
    };
    let became = |status| Some(Change::Became(status));
    for (kind, data, change, refusal) in [
        ("payment_approved", json!({ "id": "pay_1" }), became(Status::Held), None),
        (
            "payment_captured",
            json!({ "id": "pay_1", "amount": 20 }),
            Some(Change::Captured(20)),
            None,
        ),
        (
            "payment_captured",
            json!({ "id": "pay_1", "amount": 20, "balances": { "total_captured": 15 } }),
            Some(Change::Captured(15)),
            None,
        ),
        (
            "payment_capture_declined",
            refused.clone(),
            Some(Change::CaptureRefused(do_not_honour.clone())),
            None,
        ),
        (
            "payment_voided",
            json!({ "id": "pay_1" }),
            became(Status::Canceled),
            None,
        ),
        (
            "payment_expired",
            json!({ "id": "pay_1" }),
            became(Status::Canceled),
            None,
        ),
        (
            "payment_pending",
            json!({ "id": "pay_1" }),
            became(Status::RequiresAction),
            None,
        ),
        (
            "payment_declined",
            refused,
            became(Status::RequiresPaymentMethod),
            Some(do_not_honour),
        ),
        (
            "payment_declined",
            json!({ "id": "pay_1" }),
            became(Status::RequiresPaymentMethod),
            None,
        ),
        ("payment_refunded", json!({ "id": "pay_1" }), None, None),
    ] {
        let event = json!({ "id": "evt_1", "type": kind, "created_on": now.to_string(), "data": data });
        let notice = read(&event, now).unwrap();
        assert_eq!((&*notice.id, &*notice.card), ("evt_1", "pay_1"));
        assert_eq!((notice.change, notice.refusal), (change, refusal), "{event}");
    }
}

#[test]
fn a_notice_counts_only_when_it_is_signed_and_new() {
    let now: Timestamp = "2026-11-12T10:00:00Z".parse().unwrap();
    let event = |name: &str, time: &str| json!({ "id": "evt_1", "type": "payment_captured", name: time });
    assert!(read(&event("created_on", "2026-11-12T09:59:41.2877587Z"), now).is_ok());
    assert!(read(&event("timestamp", "2026-11-12T09:59:32.357+00:00"), now).is_ok());
    for wrong in [
        event("timestamp", "2026-11-12T09:54:59Z"),
        event("timestamp", "2026-11-12T10:05:01Z"),
        event("timestamp", "yesterday"),
        event("another", "2026-11-12T10:00:00Z"),
        json!({ "type": "payment_captured", "timestamp": "2026-11-12T10:00:00Z" }),
    ] {
        assert_eq!(read(&wrong, now), Err(NotSigned), "{wrong}");
    }

    let body = event("timestamp", &(now - SignedDuration::from_secs(1)).to_string()).to_string();
    let read = |gateway: &Checkout, signature: &str| {
        let headers = signed("cko-signature", signature);
        gateway.notice(&headers, body.as_bytes(), now).is_ok()
    };
    assert!(read(&checkout(), &hmac("whsec", &body)));
    assert!(!read(&checkout(), &hmac("another", &body)));
    assert!(!read(&checkout(), &hmac("whsec", &format!(" {body}"))));
    assert!(!read(&checkout(), "zz"));
    assert!(!read(&checkout(), ""));
    let without_secret = Checkout {
        webhook_secret: String::new(),
        ..checkout()
    };
    assert!(!read(&without_secret, &hmac("", &body)));
}
