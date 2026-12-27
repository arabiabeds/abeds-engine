//! Behaviour behind PgBouncer, and what the framework does when a reply is lost.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Instant;

use laravel::console::{Console, clap};
use laravel::{db, task};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};

/// Check the session settings, the statement timeout and transaction locks on this connection.
#[derive(clap::Parser)]
#[command(name = "pooler:check")]
pub struct Check {
    #[arg(long, default_value_t = 100)]
    tasks: u32,
    #[arg(long, default_value_t = 20)]
    rounds: u32,
}

#[laravel::console::command]
impl Check {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        for setting in [
            "search_path",
            "statement_timeout",
            "jit",
            "application_name",
            "TimeZone",
        ] {
            let value = db::query!("SELECT current_setting({setting})")
                .scalar::<String>()
                .await?;
            console.line(format!("{setting} = {}", value.unwrap_or_default()));
        }

        let started = Instant::now();
        let slept = db::query!("SELECT pg_sleep(4)").statement().await;
        console.line(format!(
            "4 s query: {} after {:.1} s",
            slept.err().map_or("finished".into(), |error| error.to_string()),
            started.elapsed().as_secs_f32()
        ));

        // Read, wait and write under the lock: an update is lost if the lock does not hold.
        db::query!("UPDATE pooler_counter SET n = 0").update().await?;
        let errors = Arc::new(AtomicU32::new(0));
        let started = Instant::now();
        let tasks: Vec<_> = (0..self.tasks)
            .map(|_| {
                let errors = Arc::clone(&errors);
                let rounds = self.rounds;
                task::spawn(async move {
                    for _ in 0..rounds {
                        if let Err(error) = increment().await
                            && errors.fetch_add(1, Ordering::Relaxed) < 3
                        {
                            eprintln!("{error:#}");
                        }
                    }
                })
            })
            .collect();
        for task in tasks {
            task.await?;
        }
        let counted = db::query!("SELECT n FROM pooler_counter").scalar::<i32>().await?;
        console.line(format!(
            "{} transactions from {} tasks: counter {}, errors {}, {:.1} s",
            self.tasks * self.rounds,
            self.tasks,
            counted.unwrap_or_default(),
            errors.load(Ordering::Relaxed),
            started.elapsed().as_secs_f32()
        ));
        Ok(())
    }
}

async fn increment() -> laravel::Result<()> {
    db::transaction(async |tx| {
        db::query!(tx, "SELECT pg_advisory_xact_lock(7, 7)").statement().await?;
        let n = db::query!(tx, "SELECT n FROM pooler_counter")
            .scalar::<i32>()
            .await?
            .unwrap_or_default()
            + 1;
        db::query!(tx, "UPDATE pooler_counter SET n = {n}").update().await?;
        Ok(())
    })
    .await
}

/// Lose the reply to a write that reached the server, once outside and once inside a transaction.
///
/// Point `DATABASE_URL` at `--listen`; the command itself relays to `--upstream`.
#[derive(clap::Parser)]
#[command(name = "pooler:lost-reply")]
pub struct LostReply {
    #[arg(long)]
    listen: String,
    #[arg(long)]
    upstream: String,
}

const MARKER: &str = "lose-this-reply";

#[laravel::console::command]
impl LostReply {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let armed = Arc::new(AtomicBool::new(true));
        let listener = TcpListener::bind(&self.listen).await?;
        tokio::spawn(relay(listener, self.upstream, Arc::clone(&armed)));

        db::query!("TRUNCATE pooler_writes").statement().await?;
        let outside = db::query!("INSERT INTO pooler_writes (note) VALUES ({MARKER})")
            .insert()
            .await;
        console.line(format!(
            "outside a transaction: {}, rows written: {}",
            outcome(&outside),
            rows().await?
        ));

        db::query!("TRUNCATE pooler_writes").statement().await?;
        armed.store(true, Ordering::SeqCst);
        let inside = db::transaction(async |tx| {
            db::query!(tx, "INSERT INTO pooler_writes (note) VALUES ({MARKER})")
                .insert()
                .await
        })
        .await;
        console.line(format!(
            "inside a transaction: {}, rows written: {}",
            outcome(&inside),
            rows().await?
        ));
        Ok(())
    }
}

fn outcome<T>(result: &laravel::Result<T>) -> &'static str {
    if result.is_ok() {
        "reported success"
    } else {
        "reported an error"
    }
}

async fn rows() -> laravel::Result<i64> {
    Ok(db::query!("SELECT count(*) FROM pooler_writes")
        .scalar()
        .await?
        .unwrap_or_default())
}

async fn relay(listener: TcpListener, upstream: String, armed: Arc<AtomicBool>) {
    while let Ok((client, _)) = listener.accept().await {
        let Ok(server) = TcpStream::connect(&upstream).await else {
            return;
        };
        tokio::spawn(relay_one(client, server, Arc::clone(&armed)));
    }
}

async fn relay_one(mut client: TcpStream, mut server: TcpStream, armed: Arc<AtomicBool>) {
    let (mut from_client, mut from_server) = (vec![0; 65536], vec![0; 65536]);
    let mut lose_next = false;
    loop {
        tokio::select! {
            read = client.read(&mut from_client) => {
                let Ok(read @ 1..) = read else { return };
                let sent = &from_client[..read];
                if sent.windows(MARKER.len()).any(|window| window == MARKER.as_bytes()) {
                    lose_next = armed.swap(false, Ordering::SeqCst);
                }
                if server.write_all(sent).await.is_err() { return }
            }
            read = server.read(&mut from_server) => {
                let Ok(read @ 1..) = read else { return };
                if lose_next { return }
                if client.write_all(&from_server[..read]).await.is_err() { return }
            }
        }
    }
}
