//! What a request leaves behind that ends early. One that nobody read to its end leaves a connection over which the one in
//! front of the server sends the requests of everybody: see `src/http/middleware/unread_bodies.rs`. One whose client gives
//! up leaves a statement in the database: see `src/config/database.rs`. Needs the test database: see `parity/test-db`.

use std::net::SocketAddr;

use laravel::db;
use laravel::task;
use laravel::testing::prelude::*;
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::TcpStream;

const PORTAL: &str = "portal.example.com";
const AGENCIES: &str = "agents.example.com";
/// The HTTP library itself reads what has already arrived when the answer is made, and this is more.
const LONG: usize = 600_000;

fn with_all_sites() -> Application {
    app::testing::configure()
        .with_envs([
            ("APP_URL", "https://portal.example.com"),
            ("FX_RATES_URL", "off"),
            ("RETAIL_HOST", AGENCIES),
            ("SESSION_SECRET", "synthetic-session-secret"),
        ])
        .create()
}

#[laravel::test(app = with_all_sites)]
async fn a_refusal_leaves_the_connection_to_the_next_request(app: Application) -> laravel::Result<()> {
    let mut connection = Connection::to(app).await;
    for (host, address, status) in [
        (PORTAL, "/client/v1/search/by-location", 401),
        (PORTAL, "/client/v1/nothing", 404),
        (PORTAL, "/internal/v1/clients", 401),
        (PORTAL, "/nothing", 404),
        (AGENCIES, "/retail/v1/searches", 401),
        (AGENCIES, "/nothing", 404),
    ] {
        assert_eq!(connection.post(host, address, LONG).await, status, "{host}{address}");
    }
    Ok(())
}

/// With connections as the server has them. In the other tests one is held until the test ends.
fn with_a_real_pool() -> Application {
    app::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_ENV", "testing"),
            ("DATABASE_URL", "postgres://postgres@127.0.0.1:5435/postgres"),
        ])
        .create()
}

/// The framework closes the connection two seconds after the caller has gone, and the database looks once a second.
#[laravel::test(app = with_a_real_pool)]
async fn a_statement_ends_soon_after_its_caller() -> laravel::Result<()> {
    let statement = db::query!("SELECT pg_sleep(30)::text AS for_nobody").scalar::<String>();
    assert!(task::timeout(500.milliseconds(), statement).await.is_err());
    assert!(is_anybody_waited_for().await?);
    task::sleep(5.seconds()).await;
    assert!(!is_anybody_waited_for().await?);
    Ok(())
}

async fn is_anybody_waited_for() -> laravel::Result<bool> {
    let statements =
        db::query!("SELECT count(*) FROM pg_stat_activity WHERE state = 'active' AND query LIKE '%AS for_nobody'");
    Ok(statements.scalar::<i64>().await? == Some(1))
}

struct Connection(BufReader<TcpStream>);

impl Connection {
    /// Serves the application on a port of its own.
    async fn to(app: Application) -> Self {
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address: SocketAddr = free.local_addr().unwrap();
        drop(free);
        tokio::spawn(app.serve(address));
        loop {
            if let Ok(stream) = TcpStream::connect(address).await {
                return Self(BufReader::new(stream));
            }
            tokio::task::yield_now().await;
        }
    }

    /// The status of the answer.
    async fn post(&mut self, host: &str, address: &str, length: usize) -> u16 {
        let head = format!(
            "POST {address} HTTP/1.1\r\nHost: {host}\r\nAccept: application/json\r\n\
             Content-Type: application/json\r\nContent-Length: {length}\r\n\r\n"
        );
        self.0.write_all(head.as_bytes()).await.unwrap();
        self.0.write_all(&vec![b' '; length]).await.unwrap();

        let (mut status, mut left) = (0, 0);
        loop {
            let mut line = String::new();
            self.0.read_line(&mut line).await.unwrap();
            let line = line.trim_end().to_lowercase();
            if let Some(answered) = line.strip_prefix("http/1.1 ") {
                status = answered[..3].parse().unwrap();
            } else if let Some(length) = line.strip_prefix("content-length: ") {
                left = length.parse().unwrap();
            } else if line.is_empty() {
                break;
            }
        }
        self.0.read_exact(&mut vec![0; left]).await.unwrap();
        status
    }
}
