//! One process of the shared credit load; the Go service's own functions run in the other.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use abeds_db::credit::{self, Charge, Refusal, Reservation};
use laravel::console::{Console, clap};
use laravel::db::{self, Transaction};
use laravel::task;
use serde_json::json;

/// Root first, like the Go worker's. Agency 1 is linked to client 1.
const CHAINS: [&[i64]; 6] = [&[1], &[1, 5], &[1, 5, 3], &[1, 4], &[2], &[2, 6]];

/// Reserve credit from many tasks at once and print what was granted.
#[derive(clap::Parser)]
#[command(name = "credit:load")]
pub struct Load {
    #[arg(long, default_value_t = 8)]
    workers: u64,
    #[arg(long, default_value_t = 10)]
    seconds: u64,
    #[arg(long, default_value_t = 2)]
    seed: u64,
}

#[derive(Default)]
struct Tally {
    api_granted: AtomicU32,
    api_refused: AtomicU32,
    retail_granted: AtomicU32,
    retail_refused: AtomicU32,
    reversed: AtomicU32,
    released: AtomicU32,
    link_moved: AtomicU32,
    errors: AtomicU32,
}

fn count(counter: &AtomicU32) {
    counter.fetch_add(1, Ordering::Relaxed);
}

#[laravel::console::command]
impl Load {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let tally = Arc::new(Tally::default());
        let until = Instant::now() + Duration::from_secs(self.seconds);
        let workers: Vec<_> = (0..self.workers)
            .map(|worker| task::spawn(work(Random(self.seed * 1000 + worker + 1), until, Arc::clone(&tally))))
            .collect();
        for worker in workers {
            worker.await?;
        }

        let read = |counter: &AtomicU32| counter.load(Ordering::Relaxed);
        console.line(
            json!({
                "APIGranted": read(&tally.api_granted), "APIRefused": read(&tally.api_refused),
                "RetailGranted": read(&tally.retail_granted), "RetailRefused": read(&tally.retail_refused),
                "Reversed": read(&tally.reversed), "Released": read(&tally.released),
                "LinkMoved": read(&tally.link_moved), "Errors": read(&tally.errors),
            })
            .to_string(),
        );
        Ok(())
    }
}

async fn work(mut random: Random, until: Instant, tally: Arc<Tally>) {
    while Instant::now() < until {
        let result = if random.below(2) == 0 {
            api(&mut random, &tally).await
        } else {
            retail(&mut random, &tally).await
        };
        if let Err(error) = result {
            count(&tally.errors);
            eprintln!("{error:#}");
        }
    }
}

async fn api(random: &mut Random, tally: &Tally) -> laravel::Result<()> {
    let key = format!("key-{}", 1 + random.below(2));
    let reservation = db::transaction(async |tx| credit::reserve_client(tx, &key, 1.0, 3600.0).await).await?;
    let Reservation::Granted(id) = reservation else {
        count(&tally.api_refused);
        return Ok(());
    };
    count(&tally.api_granted);
    if let Some(id) = id
        && random.below(4) == 0
    {
        db::transaction(async |tx| credit::release(tx, id).await).await?;
        count(&tally.released);
    }
    Ok(())
}

async fn retail(random: &mut Random, tally: &Tally) -> laravel::Result<()> {
    let chain: Vec<Charge> = CHAINS[random.below(CHAINS.len() as u64) as usize]
        .iter()
        .map(|&agency| Charge {
            agency,
            amount: 1.0,
            currency: "USD".into(),
        })
        .collect();

    loop {
        let booking =
            db::transaction(
                async |tx| match credit::hold_chain(tx, &chain, credit::PaidBy::Credit).await? {
                    Ok(()) => book(tx, &chain).await.map(Ok),
                    Err(refusal) => Ok(Err(refusal)),
                },
            )
            .await?;
        match booking {
            Ok(booking) => {
                count(&tally.retail_granted);
                if random.below(4) == 0 {
                    db::transaction(async |tx| reverse(tx, booking).await).await?;
                    count(&tally.reversed);
                }
                return Ok(());
            }
            Err(Refusal::LinkMoved) => count(&tally.link_moved),
            Err(_) => {
                count(&tally.retail_refused);
                return Ok(());
            }
        }
    }
}

/// The columns a booking cannot do without; the full insert is ported with retail.
async fn book(tx: &mut Transaction<'_>, chain: &[Charge]) -> laravel::Result<i64> {
    let agency = chain.last().expect("a chain has a level").agency;
    let booking = db::query!(
        tx,
        "INSERT INTO own_portal.retail_bookings
             (agency_id, user_id, status, property_id, hotel_name, checkin, checkout, nights, adults, guest_first_name,
              guest_last_name, guest_email, currency, net_total, sale_total, chain, supplier_total, supplier_currency,
              refundability, payment_method)
         VALUES ({agency}, 1, 'pending', 'H1', 'Hotel', '2099-01-01', '2099-01-02', 1, 1, 'A', 'B', 'a@b.c', 'USD', 1, 1,
              '[]', 1, 'USD', 'refundable', 'credit')
         RETURNING id"
    )
    .insert_returning_id()
    .await?
    .expect("the insert returns an id");
    for charge in chain {
        let (agency, amount, currency) = (charge.agency, abeds_db::Money(charge.amount), &charge.currency);
        db::query!(
            tx,
            "INSERT INTO own_portal.retail_ledger (agency_id, booking_id, kind, amount, currency, created_by)
             VALUES ({agency}, {booking}, 'booking', {amount}, {currency}, 'rust')"
        )
        .insert()
        .await?;
    }
    Ok(booking)
}

async fn reverse(tx: &mut Transaction<'_>, booking: i64) -> laravel::Result<()> {
    db::query!(
        tx,
        "UPDATE own_portal.retail_bookings SET status = 'failed' WHERE id = {booking}"
    )
    .update()
    .await?;
    db::query!(
        tx,
        "INSERT INTO own_portal.retail_ledger (agency_id, booking_id, kind, amount, currency, created_by)
         SELECT agency_id, booking_id, 'booking_reversal', -amount, currency, 'rust'
         FROM own_portal.retail_ledger WHERE booking_id = {booking} AND kind = 'booking'"
    )
    .insert()
    .await?;
    Ok(())
}

/// xorshift: repeatable runs without a dependency.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) % limit
    }
}
