//! What is done with the session log from outside the server. What the log does by itself is tested in `abeds-sessionlog`.

use std::sync::LazyLock;

use abeds_sessionlog::{Entry, EntryKind, Kind, Meta, NewSession, Recorder};
use app::services::session_log::SessionLog;
use laravel::prelude::*;
use laravel::testing::prelude::*;
use serde_json::Value;
use tempfile::TempDir;

static LOG: LazyLock<TempDir> = LazyLock::new(|| tempfile::tempdir().unwrap());

fn with_a_log() -> Application {
    app::testing::configure()
        .with_env("SESSION_LOG_DIR", LOG.path().to_str().unwrap())
        .create()
}

fn without_a_log() -> Application {
    app::testing::configure().create()
}

/// What a command says that it has done.
async fn report(app: &Application, command: &[&str]) -> laravel::Result<Value> {
    let done = app.command_args(command).await;
    Ok(serde_json::from_str(done.assert_successful().output())?)
}

#[laravel::test(app = with_a_log)]
async fn the_log_is_copied_and_pruned_from_outside(app: Application) -> laravel::Result<()> {
    let log = app.resolve::<SessionLog>().await;
    let log = log.0.as_ref().unwrap();
    let session = NewSession {
        kind: Kind::Shopping,
        principal: "key1".to_owned(),
        client_id: "key1".to_owned(),
        organization_id: 1,
    };
    let recorder = Recorder::new(log.clone(), session);
    let entry = Entry::new(EntryKind::ClientRequest, "POST /search", Meta::new());
    recorder.record(entry).await;
    recorder.finish(true).await;
    log.flush().await;

    let copies = tempfile::tempdir()?;
    let backup = [
        "session-log:backup",
        copies.path().to_str().unwrap(),
        "--keep-days",
        "30",
    ];
    // The catalog and the day, and then nothing, because neither has changed.
    for copied in [2, 0] {
        let report = report(&app, &backup).await?;
        assert_eq!(report["copied"].as_array().unwrap().len(), copied, "{report}");
    }

    assert_eq!(report(&app, &["session-log:prune"]).await?["days_deleted"], 0);
    app.travel(100.days());
    assert_eq!(report(&app, &["session-log:prune"]).await?["sessions_deleted"], 1);
    Ok(())
}

#[laravel::test(app = without_a_log)]
async fn there_may_be_no_log(app: Application) {
    for command in ["session-log:backup copies", "session-log:prune"] {
        let done = app.command(command).await;
        done.assert_failed().assert_error_output_contains("SESSION_LOG_DIR");
    }
}
