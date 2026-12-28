//! E-mails through Mailgun, which is faked: nothing leaves.

use app::config::mail::Mailgun;
use app::services::mailgun;
use laravel::foundation::ApplicationBuilder;
use laravel::http::client::{self, Request};
use laravel::mail::{self, Attachment, Message};
use laravel::testing::prelude::*;
use serde_json::json;

fn configure() -> ApplicationBuilder {
    app::testing::configure().with_envs([("MAILGUN_API_KEY", "key-made-up"), ("MAILGUN_DOMAIN", "mg.example")])
}

fn with_mailgun() -> Application {
    configure().create()
}

fn with_sender() -> Application {
    configure()
        .with_envs([
            ("MAIL_FROM", "Reservations <book@mg.example>"),
            ("MAILGUN_BASE_URL", "https://api.eu.mailgun.net/"),
        ])
        .create()
}

fn without_key() -> Application {
    app::testing::configure().with_env("MAILGUN_API_KEY", "").create()
}

fn without_domain() -> Application {
    configure().with_env("MAILGUN_DOMAIN", "").create()
}

fn message() -> Message {
    Message::new()
        .subject("Change request")
        .text("Dear team")
        .reply_to("ops@example.com")
        .tag("category", "booking-change-request")
}

fn fields(request: &Request) -> Vec<(String, String)> {
    let body = std::str::from_utf8(request.body()).unwrap();
    url::form_urlencoded::parse(body.as_bytes()).into_owned().collect()
}

#[laravel::test(app = with_mailgun)]
async fn an_email_leaves_with_everything_mailgun_needs() -> laravel::Result<()> {
    let http = client::fake().with(
        "api.mailgun.net/*",
        json!({"id": "<1@mg.example>", "message": "Queued."}),
    );

    let sent = mail::to(["hotel@example.com", "ops@example.com"])
        .send(message())
        .await?;

    assert_eq!(sent.id(), Some("<1@mg.example>"));
    http.assert_sent_count(1);
    http.assert_sent(|request| {
        let expected = [
            ("from", "ArabiaBeds <no-reply@mg.example>"),
            ("to", "hotel@example.com"),
            ("to", "ops@example.com"),
            ("subject", "Change request"),
            ("text", "Dear team"),
            ("h:Reply-To", "ops@example.com"),
            ("o:tag", "booking-change-request"),
        ];
        assert_eq!(
            fields(request),
            expected.map(|(name, value)| (name.to_owned(), value.to_owned()))
        );
        // api:key-made-up
        assert!(request.has_header("authorization", "Basic YXBpOmtleS1tYWRlLXVw"));
        request.url() == "https://api.mailgun.net/v3/mg.example/messages"
    });
    Ok(())
}

#[laravel::test(app = with_mailgun)]
async fn a_file_goes_along_with_the_fields() -> laravel::Result<()> {
    let http = client::fake().with("*", json!({"id": "<2@mg.example>"}));
    let voucher = Attachment::from_bytes("%PDF-made-up", "voucher-1.pdf");

    mail::to(["agent@example.com", "agency@example.com"])
        .send(message().attach(voucher))
        .await?;

    http.assert_sent(|request| {
        let body = request.data();
        assert_eq!(body["subject"], "Change request");
        assert_eq!(body["o:tag"], "booking-change-request");
        let [file] = request.files() else {
            panic!("{:?}", request.files())
        };
        assert_eq!(file.contents(), b"%PDF-made-up");
        assert_eq!(file.content_type(), "application/pdf");
        request.has_file("attachment", "voucher-1.pdf")
    });
    Ok(())
}

#[laravel::test(app = with_sender)]
async fn sender_and_address_can_be_set() -> laravel::Result<()> {
    let http = client::fake().with("api.eu.mailgun.net/*", "not JSON");

    let sent = mail::to("hotel@example.com").send(message()).await?;

    assert_eq!(sent.id(), Some(""));
    http.assert_sent(|request| {
        assert_eq!(fields(request)[0].1, "Reservations <book@mg.example>");
        request.url() == "https://api.eu.mailgun.net/v3/mg.example/messages"
    });
    Ok(())
}

#[laravel::test(app = with_mailgun)]
async fn a_refusal_is_an_error_with_what_mailgun_says() {
    let _http = client::fake().with("*", client::response().status(401).body("Forbidden\n"));

    let error = mail::to("hotel@example.com").send(message()).await.unwrap_err();

    assert_eq!(error.to_string(), "mailgun: 401 Forbidden");
}

#[laravel::test(app = with_mailgun)]
async fn what_would_be_lost_is_refused() {
    let http = client::fake();

    let sent = mail::to("hotel@example.com")
        .cc("other@example.com")
        .send(message())
        .await;

    assert!(sent.unwrap_err().to_string().contains("copies"));
    http.assert_nothing_sent();
}

#[laravel::test(app = without_key)]
async fn without_a_key_nothing_leaves(app: Application) -> laravel::Result<()> {
    let http = client::fake();

    mail::to("hotel@example.com").send(message()).await?;

    assert_eq!(app.config().mail.default, "log");
    http.assert_nothing_sent();
    Ok(())
}

#[laravel::test(app = without_domain)]
async fn a_key_without_a_domain_stops_the_start(app: Application) {
    let error = mailgun::check(app.config().section::<Mailgun>()).unwrap_err();
    assert!(error.to_string().contains("MAILGUN_DOMAIN"));
}
