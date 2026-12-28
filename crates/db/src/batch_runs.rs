//! The long jobs that run beside the server, each with a row that it stamps while it is alive.

use jiff::{SignedDuration, Timestamp};
use laravel::Result;
use laravel::db;
use serde::Serialize;
use serde_json::Value;
use serde_json::value::RawValue;

use abeds_foundation::json;

use crate::text_array::TextArray;

#[derive(Debug, Serialize, db::FromRow)]
pub struct BatchRun {
    pub id: i64,
    pub mode: String,
    /// What it was started with, to start it again.
    #[db(json)]
    pub args: Vec<String>,
    /// It only writes down what it would change.
    pub dry_run: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub host: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub container: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub image: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pid: Option<i32>,
    /// `running`, `finished` or `failed`. A job that was killed stays `running` and is not stamped any more.
    pub status: String,
    pub started_at: Timestamp,
    pub heartbeat_at: Timestamp,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<Timestamp>,
    #[db(json)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<Box<RawValue>>,
    #[db(json)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<Box<RawValue>>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
    /// What ended it, when it did not end by itself.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub signal: String,
    /// When it was looked at, by the clock that stamps it.
    #[serde(skip)]
    pub seen_at: Timestamp,
}

/// What a job tells about itself when it starts. An empty text is one that it does not know.
#[derive(Clone, Copy, Debug)]
pub struct Job<'a> {
    pub mode: &'a str,
    pub args: &'a [String],
    pub dry_run: bool,
    pub host: &'a str,
    pub container: &'a str,
    pub image: &'a str,
    pub version: &'a str,
    pub pid: u32,
}

/// Writes down that a job runs, and gives it its id.
pub async fn start(job: &Job<'_>) -> Result<i64> {
    let args = json::to_raw(&job.args)?.get().to_owned();
    let pid = i64::from(job.pid);
    let id = db::query!(
        "INSERT INTO own_portal.batch_runs (mode, args, dry_run, host, container, image, version, pid)
         VALUES ({job.mode}, {args}::text::jsonb, {job.dry_run}, nullif({job.host}, ''), nullif({job.container}, ''),
                 nullif({job.image}, ''), nullif({job.version}, ''), {pid})
         RETURNING id"
    );
    let id = id.insert_returning_id().await?;
    id.ok_or_else(|| laravel::Error::msg("a new batch run has no id"))
}

/// Stamps a running job, with how far it has come. Without a progress the last one stays.
pub async fn stamp(id: i64, progress: Option<&str>) -> Result<()> {
    db::query!(
        "UPDATE own_portal.batch_runs
         SET heartbeat_at = now(), progress = coalesce({progress}::text::jsonb, progress)
         WHERE id = {id} AND status = 'running'"
    )
    .update()
    .await?;
    Ok(())
}

/// How a job ended.
#[derive(Clone, Copy, Debug, Default)]
pub struct End<'a> {
    pub progress: Option<&'a str>,
    /// What it has done, as JSON. A job that failed has none.
    pub summary: Option<&'a str>,
    /// Empty when it did what it was started for.
    pub error: &'a str,
    pub signal: &'a str,
}

pub async fn finish(id: i64, end: &End<'_>) -> Result<()> {
    let status = if end.error.is_empty() { "finished" } else { "failed" };
    db::query!(
        "UPDATE own_portal.batch_runs
         SET status = {status}, finished_at = now(), heartbeat_at = now(),
             progress = coalesce({end.progress}::text::jsonb, progress), summary = {end.summary}::text::jsonb,
             error = nullif({end.error}, ''), signal = nullif({end.signal}, '')
         WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(())
}

/// The first job of these kinds that has started before the one with this id and is still at work: its id and its kind. One
/// that only writes down what it would change is nobody's concern, and one that was not stamped for `alive` is dead.
pub async fn ahead(id: i64, modes: &[&str], alive: SignedDuration) -> Result<Option<(i64, String)>> {
    let modes = TextArray(modes);
    let seconds = alive.as_secs_f64();
    let ahead = db::query!(
        "SELECT id, mode FROM own_portal.batch_runs
         WHERE id < {id} AND status = 'running' AND NOT dry_run AND mode = ANY({modes}::text[])
           AND heartbeat_at > now() - make_interval(secs => {seconds})
         ORDER BY id
         LIMIT 1"
    );
    Ok(ahead.select_as().await?.into_iter().next())
}

/// What a job was asked for and what it has done, for those who draw conclusions from it.
#[derive(Debug, db::FromRow)]
pub struct Past {
    pub mode: String,
    #[db(json)]
    pub args: Vec<String>,
    pub started_at: Timestamp,
    /// `None` when it is still at work.
    pub finished_at: Option<Timestamp>,
    #[db(json)]
    pub summary: Option<Value>,
}

/// The newest jobs of these kinds that have changed something and did not fail. One that is still at work counts unless it
/// was not stamped for `alive`.
pub async fn done_or_alive(modes: &[&str], alive: SignedDuration) -> Result<Vec<Past>> {
    let modes = TextArray(modes);
    let seconds = alive.as_secs_f64();
    db::query!(
        "SELECT mode, args, started_at, finished_at, summary FROM own_portal.batch_runs
         WHERE mode = ANY({modes}::text[]) AND NOT dry_run
           AND (status = 'finished'
                OR (status = 'running' AND heartbeat_at > now() - make_interval(secs => {seconds})))
         ORDER BY started_at DESC
         LIMIT 500"
    )
    .select_as()
    .await
}

/// Every running job, however old, because one that died weeks ago still wants to be started again, and the newest
/// `limit` of the others. The newest comes first.
pub async fn newest(limit: i64) -> Result<Vec<BatchRun>> {
    db::query!(
        "SELECT id, mode, args, dry_run, coalesce(host, '') AS host, coalesce(container, '') AS container,
                coalesce(image, '') AS image, coalesce(version, '') AS version, nullif(pid, 0) AS pid, status, started_at,
                heartbeat_at, finished_at, progress, summary, coalesce(error, '') AS error, coalesce(signal, '') AS signal,
                now() AS seen_at
         FROM own_portal.batch_runs
         WHERE status = 'running'
            OR id IN (SELECT id FROM own_portal.batch_runs WHERE status <> 'running'
                      ORDER BY started_at DESC, id DESC LIMIT {limit})
         ORDER BY started_at DESC, id DESC"
    )
    .select_as()
    .await
}
