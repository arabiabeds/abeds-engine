//! What the store does by itself: retention, copies, and writing under load.

use std::path::Path;

use abeds_foundation::seal::Sealer;
use abeds_sessionlog::store::{Filter, Settings};
use abeds_sessionlog::{Entry, EntryKind, Kind, Meta, NewSession, Recorder, Relation, SessionId, Store};
use jiff::{Timestamp, ToSpan as _};
use laravel::Application;
use laravel::db::DatabaseManager;

const KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";

fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .create()
}

#[laravel::test(app = app)]
async fn a_log_that_would_keep_nothing_is_refused(app: Application) -> laravel::Result<()> {
    let directory = tempfile::tempdir()?;
    for days in [0, -1] {
        let settings = Settings {
            retention_days: days,
            ..Settings::new(directory.path())
        };
        let databases = app.resolve::<DatabaseManager>().await.into();
        assert!(Store::open(databases, Sealer::new(KEY)?, settings).await.is_err());
    }
    Ok(())
}

#[laravel::test(app = app)]
async fn a_day_past_retention_keeps_only_what_was_booked(app: Application) -> laravel::Result<()> {
    let directory = tempfile::tempdir()?;
    let store = open(&app, directory.path()).await?;
    let (booked, searched) = (session(&store), session(&store));
    booked.record(request(b"kept")).await;
    booked.link("IT-1", Relation::Created).await;
    searched.record(request(b"deleted")).await;
    let (booked, searched) = (booked.id().await, searched.id().await);
    store.flush().await;
    let file = store.find(&booked).await?.unwrap().file;

    let last_day_kept = Timestamp::now().checked_add((30 * 24).hours())?;
    assert_eq!(store.maintain(last_day_kept).await?.days_deleted, 0);
    let report = store.maintain(last_day_kept.checked_add(24.hours())?).await?;
    assert_eq!((report.days_deleted, report.failures.len()), (1, 0));
    assert_eq!((report.sessions_archived, report.sessions_deleted), (1, 1));

    assert!(!directory.path().join(&file).exists());
    assert!(store.find(&searched).await?.is_none());
    let kept = store.find(&booked).await?.unwrap();
    assert_eq!(kept.file, format!("archive/{}.sqlite", booked.day().strftime("%Y-%m")));
    assert_eq!(store.body(&kept, 1).await?.unwrap(), b"kept");

    // What still comes in for the booking follows it into the archive.
    let follow_up = Recorder::resume(store.clone(), &booked).await?.unwrap();
    follow_up.note("follow_up", Meta::new()).await;
    store.flush().await;
    assert_eq!(store.entries(&kept).await?.len(), 2);
    assert!(!directory.path().join(&file).exists());
    store.close().await;
    Ok(())
}

#[laravel::test(app = app)]
async fn a_backup_copies_only_what_changed(app: Application) -> laravel::Result<()> {
    let (directory, copies) = (tempfile::tempdir()?, tempfile::tempdir()?);
    let store = open(&app, directory.path()).await?;
    let recorder = session(&store);
    recorder.record(request(b"first")).await;
    let id = recorder.id().await;
    store.flush().await;

    let day = store.find(&id).await?.unwrap().file;
    let first = store.backup(copies.path(), None).await?;
    assert_eq!(first.copied, ["catalog.sqlite", day.as_str()]);
    let second = store.backup(copies.path(), None).await?;
    assert_eq!((second.copied.len(), second.skipped), (0, 2));

    recorder.record(request(b"second")).await;
    store.flush().await;
    let old_day = copies.path().join("days/2020-01-01.sqlite");
    tokio::fs::write(&old_day, "").await?;
    let third = store.backup(copies.path(), Some(90)).await?;
    assert!(third.copied.contains(&day));
    assert_eq!(third.pruned, ["days/2020-01-01.sqlite"]);
    store.close().await;

    let copy = open(&app, copies.path()).await?;
    let session = copy.find(&id).await?.unwrap();
    assert_eq!(copy.entries(&session).await?.len(), 2);
    assert_eq!(copy.body(&session, 2).await?.unwrap(), b"second");
    copy.close().await;
    Ok(())
}

#[laravel::test(app = app)]
async fn sessions_written_together_keep_their_entries_in_order(app: Application) -> laravel::Result<()> {
    const SESSIONS: usize = 40;
    const ENTRIES: usize = 60;

    let directory = tempfile::tempdir()?;
    let store = open(&app, directory.path()).await?;
    let writers = (0..SESSIONS).map(|_| {
        let recorder = session(&store);
        tokio::spawn(async move {
            for number in 0..ENTRIES {
                recorder.record(request(number.to_string().as_bytes())).await;
            }
            recorder.finish(true).await;
        })
    });
    for writer in writers.collect::<Vec<_>>() {
        writer.await?;
    }
    store.flush().await;

    let (sessions, total) = store.list(Filter::default()).await?;
    assert_eq!(total, SESSIONS as u64);
    for session in sessions {
        let entries = store.entries(&session).await?;
        let sequence: Vec<i64> = entries.iter().map(|entry| entry.seq).collect();
        assert_eq!(sequence, (1..=ENTRIES as i64).collect::<Vec<_>>());
        let last = store.body(&session, ENTRIES as i64).await?.unwrap();
        assert_eq!(last, (ENTRIES - 1).to_string().as_bytes());
    }
    assert_eq!(store.stats().await?.dropped, 0);

    // A request that outlives the log ends all the same.
    store.close().await;
    let late = session(&store);
    late.note("late", Meta::new()).await;
    late.finish(true).await;
    Ok(())
}

#[test]
fn an_id_carries_its_day() {
    let id = SessionId::mint("2026-12-24T23:59:59Z".parse().unwrap());
    assert!(id.as_str().starts_with("ses_20261224_"));
    assert_eq!(id.day().to_string(), "2026-12-24");
    assert_eq!(SessionId::parse(id.as_str()), Some(id));

    let random = "0123456789abcdef0123456789abcdef";
    assert!(SessionId::parse(&format!("ses_20261224_{random}")).is_some());
    for refused in [
        String::new(),
        format!("ses_20261324_{random}"),
        format!("ses_2026122_{random}"),
        format!("ses_20261224_{}", random.to_uppercase()),
        format!("ses_20261224_{random}0"),
        format!("ses_20261224_{random}/../x"),
        format!("ses_+0261224_{random}"),
        format!("ses_2026çç_{random}"),
    ] {
        assert_eq!(SessionId::parse(&refused), None, "{refused}");
    }
}

fn session(store: &Store) -> Recorder {
    let session = NewSession {
        kind: Kind::Shopping,
        principal: "key1".to_owned(),
        client_id: "key1".to_owned(),
        organization_id: 1,
    };
    Recorder::new(store.clone(), session)
}

fn request(body: &[u8]) -> Entry {
    Entry::new(EntryKind::ClientRequest, "POST /search", Meta::new()).with_body(body.to_vec(), "text/plain")
}

async fn open(app: &Application, directory: &Path) -> laravel::Result<Store> {
    let databases = app.resolve::<DatabaseManager>().await.into();
    Store::open(databases, Sealer::new(KEY)?, Settings::new(directory)).await
}
