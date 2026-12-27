//! Events on their way to a client's own server. The server is a listener of the test: every name leads to
//! this machine, so nothing leaves it. Needs the test database: see `parity/test-db`.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use abeds_db::partner_events::{self, Event};
use abeds_db::webhooks::{Delivery, Filter};
use abeds_foundation::seal::Sealer;
use abeds_webhooks::{Network, Webhooks};
use laravel::db;
use laravel::http::client::reqwest::dns::{Addrs, Name, Resolve, Resolving};
use laravel::{Application, Result};
use serde_json::Value;
use serde_json::value::to_raw_value;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::sleep;

fn app() -> Application {
    Application::configure()
        .with_migrations(abeds_db::migrations())
        .with_schema(abeds_db::schema())
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "postgres://postgres@127.0.0.1:5435/abeds_test")
        .refresh_database()
        .create()
}

/// Every name is this machine.
struct Here;

impl Resolve for Here {
    fn resolve(&self, _: Name) -> Resolving {
        let here: Vec<SocketAddr> = vec![(Ipv4Addr::LOCALHOST, 0).into()];
        Box::pin(async { Ok(Box::new(here.into_iter()) as Addrs) })
    }
}

fn sealer() -> Sealer {
    Sealer::new("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap()
}

fn webhooks(may_call: fn(IpAddr) -> bool) -> Webhooks {
    Webhooks::new(sealer(), Network::new(Arc::new(Here), may_call))
}

#[derive(Clone, Debug)]
struct Received {
    path: String,
    headers: BTreeMap<String, String>,
    body: String,
}

/// The client's server. What it answers depends on the path. Every request has a connection of its own.
struct Server {
    port: u16,
    received: Arc<Mutex<Vec<Received>>>,
}

impl Server {
    async fn start() -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let received: Arc<Mutex<Vec<Received>>> = Arc::default();
        let log = received.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(answer(stream, log.clone()));
            }
        });
        Self { port, received }
    }

    fn received(&self) -> Vec<Received> {
        self.received.lock().unwrap().clone()
    }
}

async fn answer(mut stream: TcpStream, log: Arc<Mutex<Vec<Received>>>) {
    let mut bytes = Vec::new();
    let received = loop {
        if stream.read_buf(&mut bytes).await.unwrap() == 0 {
            return;
        }
        if let Some(received) = read(&bytes) {
            break received;
        }
    };
    let path = received.path.clone();
    log.lock().unwrap().push(received);
    let answer = match &*path {
        "/broken" => "HTTP/1.1 500 Internal Server Error\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
        "/moved" => "HTTP/1.1 302 Found\r\nlocation: /elsewhere\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
        "/endless" => "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n",
        "/silent" => "",
        // Long enough for another process to come by.
        "/slow" => {
            sleep(Duration::from_millis(200)).await;
            "HTTP/1.1 204 No Content\r\nconnection: close\r\n\r\n"
        }
        _ => "HTTP/1.1 204 No Content\r\nconnection: close\r\n\r\n",
    };
    stream.write_all(answer.as_bytes()).await.unwrap();
    while path == "/endless" && stream.write_all(b"5\r\nhello\r\n").await.is_ok() {}
    // Whoever has no answer waits for one.
    while path == "/silent" && stream.read_buf(&mut bytes).await.is_ok_and(|read| read > 0) {}
}

/// The request, once all of it is there.
fn read(bytes: &[u8]) -> Option<Received> {
    let text = std::str::from_utf8(bytes).ok()?;
    let (head, body) = text.split_once("\r\n\r\n")?;
    let mut lines = head.lines();
    let path = lines.next()?.split(' ').nth(1)?.to_owned();
    let headers: BTreeMap<String, String> = lines
        .filter_map(|line| line.split_once(": "))
        .map(|(name, value)| (name.to_lowercase(), value.to_owned()))
        .collect();
    let length: usize = headers.get("content-length")?.parse().ok()?;
    (body.len() == length).then(|| Received {
        path,
        headers,
        body: body.to_owned(),
    })
}

/// A client whose events go to `address`. A subscription is refused without HTTPS, which the server of the
/// test does not speak, so the address is changed afterwards.
async fn subscribed(webhooks: &Webhooks, client_id: &str, address: &str) -> Result<String> {
    let subscribed = webhooks
        .subscribe(client_id, false, "https://hooks.example/", &[])
        .await;
    db::query!("UPDATE own_portal.partner_webhook_subscriptions SET url = {address} WHERE client_id = {client_id}")
        .update()
        .await?;
    Ok(subscribed.unwrap().secret.unwrap())
}

async fn queue(client_id: &str, itinerary_id: &str) -> Result<i64> {
    let event = Event {
        client_id,
        kind: "booking.cancelled",
        itinerary_id,
        booking_id: "ABD-1",
    };
    let data = to_raw_value(&serde_json::json!({"note": "a < b & \"c\" é"}))?;
    let id = db::transaction(async |tx| partner_events::queue(tx, &event, &data).await).await?;
    Ok(id.unwrap())
}

async fn log(webhooks: &Webhooks, client_id: &str) -> Vec<Delivery> {
    let filter = Filter {
        client_id: Some(client_id),
        status: "",
        event_type: "",
        itinerary_id: "",
    };
    webhooks.deliveries(&filter, 0, 0).await.unwrap().deliveries
}

/// The signature as a client computes it, with a program that is not ours.
fn signed(secret: &str, timestamp: &str, body: &str) -> String {
    use std::io::Write as _;
    use std::process::{Command, Stdio};
    let mut openssl = Command::new("openssl")
        .args(["dgst", "-sha256", "-hmac", secret])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = openssl.stdin.take().unwrap();
    input.write_all(format!("{timestamp}.{body}").as_bytes()).unwrap();
    drop(input);
    let output = String::from_utf8(openssl.wait_with_output().unwrap().stdout).unwrap();
    format!("sha256={}", output.trim().rsplit(' ').next().unwrap())
}

#[laravel::test(app = app)]
async fn an_event_arrives_signed() -> Result<()> {
    let (server, webhooks) = (Server::start().await, webhooks(|_| true));
    let address = format!("http://hooks.example:{}/events?from=abeds", server.port);
    let secret = subscribed(&webhooks, "key-1", &address).await?;
    let id = queue("key-1", "1088").await?;
    webhooks.send_due().await?;

    let [received] = &server.received()[..] else {
        panic!("one request, not {:?}", server.received());
    };
    assert_eq!(received.path, "/events?from=abeds");
    let header = |name: &str| received.headers.get(name).map(String::as_str).unwrap_or_default();
    assert_eq!(header("content-type"), "application/json");
    assert_eq!(header("user-agent"), "ArabiaBeds-Webhooks/1");
    assert_eq!(header("x-abeds-event"), "booking.cancelled");
    assert_eq!(header("x-abeds-delivery"), id.to_string());
    let timestamp = header("x-abeds-timestamp");
    assert!(timestamp.parse::<i64>().is_ok_and(|at| at > 1_700_000_000));
    assert_eq!(header("x-abeds-signature"), signed(&secret, timestamp, &received.body));
    let body: Value = serde_json::from_str(&received.body)?;
    assert_eq!(body["event_type"], "booking.cancelled");
    assert_eq!(body["itinerary_id"], "1088");
    assert_eq!(body["data"]["note"], "a < b & \"c\" é");

    let [delivery] = &log(&webhooks, "key-1").await[..] else {
        panic!("one delivery");
    };
    assert_eq!((&*delivery.status, delivery.attempts), ("delivered", 1));
    assert_eq!((delivery.last_status_code, &*delivery.last_error), (Some(204), ""));
    assert!(delivery.delivered_at.is_some());
    // What is delivered is not sent again.
    webhooks.send_due().await?;
    assert_eq!(server.received().len(), 1);
    Ok(())
}

#[laravel::test(app = app)]
async fn what_did_not_arrive_waits_for_its_next_attempt() -> Result<()> {
    let (server, webhooks) = (Server::start().await, webhooks(|_| true));
    let closed = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?.local_addr()?.port();
    let cases = [
        (
            "broken",
            format!("http://hooks.example:{}/broken", server.port),
            Some(500),
            "HTTP 500",
        ),
        // Not followed: `/elsewhere` would have taken it.
        (
            "moved",
            format!("http://hooks.example:{}/moved", server.port),
            Some(302),
            "HTTP 302",
        ),
        (
            "closed",
            format!("http://hooks.example:{closed}/"),
            None,
            "connection failed: ",
        ),
        (
            "no address",
            "nowhere".to_owned(),
            None,
            "the subscription URL is not usable",
        ),
    ];
    for (client_id, address, ..) in &cases {
        subscribed(&webhooks, client_id, address).await?;
        queue(client_id, "1088").await?;
    }
    webhooks.send_due().await?;
    for (client_id, _, status_code, error) in &cases {
        let delivery = log(&webhooks, client_id).await.remove(0);
        assert_eq!((&*delivery.status, delivery.attempts), ("pending", 1), "{client_id}");
        assert_eq!(delivery.last_status_code, *status_code, "{client_id}");
        assert!(
            delivery.last_error.starts_with(error),
            "{client_id}: {}",
            delivery.last_error
        );
        let wait = delivery
            .next_attempt_at
            .duration_since(delivery.last_attempt_at.unwrap());
        assert!((58..=62).contains(&wait.as_secs()), "{client_id}: {wait}");
    }
    let paths: Vec<String> = server.received().into_iter().map(|received| received.path).collect();
    assert!(!paths.iter().any(|path| path == "/elsewhere"), "{paths:?}");
    Ok(())
}

#[laravel::test(app = app)]
async fn a_client_cannot_hold_us_up() -> Result<()> {
    let (server, webhooks) = (Server::start().await, webhooks(|_| true));
    for path in ["silent", "endless"] {
        let address = format!("http://hooks.example:{}/{path}", server.port);
        subscribed(&webhooks, path, &address).await?;
        queue(path, "1088").await?;
    }
    let sent = tokio::time::timeout(Duration::from_secs(20), webhooks.send_due()).await;
    sent.expect("both come to an end")?;
    let silent = log(&webhooks, "silent").await.remove(0);
    assert_eq!(
        (&*silent.status, &*silent.last_error),
        ("pending", "no response within 10s")
    );
    let endless = log(&webhooks, "endless").await.remove(0);
    assert_eq!((&*endless.status, endless.last_status_code), ("delivered", Some(200)));
    Ok(())
}

#[laravel::test(app = app)]
async fn our_own_network_is_never_called() -> Result<()> {
    let server = Server::start().await;
    // As it is in production, except that every name leads here.
    let strict = Webhooks::new(sealer(), Network::new(Arc::new(Here), |address| !address.is_loopback()));
    let refusal = strict
        .subscribe("key-1", false, "https://hooks.example/", &[])
        .await
        .unwrap_err();
    assert_eq!(refusal.field, "url");

    // The addresses were fine when the clients subscribed.
    let once = webhooks(|_| true);
    let port = server.port;
    let addresses = [
        format!("http://hooks.example:{port}/"),
        format!("http://127.0.0.1:{port}/"),
        format!("http://2130706433:{port}/"),
        format!("http://0x7f.1:{port}/"),
    ];
    for address in &addresses {
        subscribed(&once, address, address).await?;
        queue(address, "1088").await?;
    }
    strict.send_due().await?;
    for address in &addresses {
        let delivery = log(&strict, address).await.remove(0);
        let error = "the webhook URL resolves to a private, loopback, link-local or reserved address";
        assert_eq!(delivery.last_error, error, "{address}");
        assert_eq!(delivery.last_status_code, None);
    }
    assert!(server.received().is_empty());
    Ok(())
}

#[laravel::test(app = app)]
async fn the_network_of_a_server_is_the_public_one() -> Result<()> {
    let webhooks = Webhooks::new(sealer(), Network::public());
    for url in [
        "https://localhost/",
        "https://127.0.0.1/",
        "https://[::ffff:10.0.0.1]/",
        "https://169.254.169.254/",
    ] {
        let refusal = webhooks.subscribe("key-1", false, url, &[]).await.unwrap_err();
        assert!(
            refusal.message.contains("private, loopback"),
            "{url}: {}",
            refusal.message
        );
    }
    // An address of its own is not looked up.
    webhooks
        .subscribe("key-1", false, "https://8.8.8.8/hook", &[])
        .await
        .unwrap();
    Ok(())
}

#[laravel::test(app = app)]
async fn two_servers_do_not_send_the_same_event() -> Result<()> {
    let (server, webhooks) = (Server::start().await, webhooks(|_| true));
    let address = format!("http://hooks.example:{}/slow", server.port);
    subscribed(&webhooks, "key-1", &address).await?;
    for itinerary in 0..30 {
        queue("key-1", &itinerary.to_string()).await?;
    }
    let (first, second) = tokio::join!(webhooks.send_due(), webhooks.send_due());
    first.and(second)?;
    let mut sent: Vec<String> = server
        .received()
        .iter()
        .map(|one| one.headers["x-abeds-delivery"].clone())
        .collect();
    assert_eq!(sent.len(), 30);
    sent.sort();
    sent.dedup();
    assert_eq!(sent.len(), 30);
    let deliveries = log(&webhooks, "key-1").await;
    assert!(
        deliveries
            .iter()
            .all(|delivery| delivery.status == "delivered" && delivery.attempts == 1)
    );
    Ok(())
}

#[laravel::test(app = app)]
async fn a_secret_that_is_lost_concerns_only_its_client() -> Result<()> {
    let (server, webhooks) = (Server::start().await, webhooks(|_| true));
    let address = format!("http://hooks.example:{}/", server.port);
    for client_id in ["lost", "fine"] {
        subscribed(&webhooks, client_id, &address).await?;
        queue(client_id, "1088").await?;
    }
    db::query!(
        "UPDATE own_portal.partner_webhook_subscriptions SET secret_ciphertext = decode('00', 'hex')
         WHERE client_id = 'lost'"
    )
    .update()
    .await?;
    webhooks.send_due().await?;
    let lost = log(&webhooks, "lost").await.remove(0);
    assert_eq!(
        (&*lost.status, &*lost.last_error),
        ("pending", "the signing secret cannot be read")
    );
    assert_eq!(log(&webhooks, "fine").await[0].status, "delivered");
    assert_eq!(server.received().len(), 1);
    Ok(())
}

#[laravel::test(app = app)]
async fn nothing_is_sent_after_a_client_has_unsubscribed() -> Result<()> {
    let (server, webhooks) = (Server::start().await, webhooks(|_| true));
    let address = format!("http://hooks.example:{}/", server.port);
    subscribed(&webhooks, "key-1", &address).await?;
    queue("key-1", "1088").await?;
    webhooks.unsubscribe("key-1").await.unwrap();
    subscribed(&webhooks, "key-1", &address).await?;
    webhooks.send_due().await?;
    assert!(server.received().is_empty());
    let delivery = log(&webhooks, "key-1").await.remove(0);
    assert_eq!(
        (&*delivery.status, &*delivery.last_error),
        ("failed", "subscription removed")
    );
    Ok(())
}

#[laravel::test(app = app)]
async fn a_ping_is_sent_while_the_client_waits() -> Result<()> {
    let (server, webhooks) = (Server::start().await, webhooks(|_| true));
    let address = format!("http://hooks.example:{}/broken", server.port);
    subscribed(&webhooks, "key-1", &address).await?;
    let delivery = webhooks.test("key-1").await.unwrap();
    // It has failed for good, because the client is looking at it.
    assert_eq!((&*delivery.status, delivery.attempts), ("failed", 1));
    assert_eq!(
        (delivery.last_status_code, &*delivery.last_error),
        (Some(500), "HTTP 500")
    );
    let received = server.received().remove(0);
    assert_eq!(received.headers["x-abeds-event"], "ping");
    let body: Value = serde_json::from_str(&received.body)?;
    assert_eq!(
        body["data"]["message"],
        "This is a test delivery from the ArabiaBeds Partner API."
    );
    webhooks.send_due().await?;
    assert_eq!(server.received().len(), 1);
    Ok(())
}
