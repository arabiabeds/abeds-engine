//! The writer: one task that takes changes off the queue and writes them in batches.
//!
//! ```text
//! compress and encrypt -> lock `known` -> begin on the catalog and each file
//!   -> the changes in order -> commit the files -> commit the catalog
//! ```
//!
//! Changes are applied in the order they were queued. A batch that fails is logged and lost as a
//! whole, and the writer goes on with the next one.
//!
//! A session's row exists twice, in the catalog and in its file, and both are kept equal.

use std::collections::HashMap;
use std::io::Write as _;

use abeds_foundation::json;
use flate2::Compression;
use flate2::write::GzEncoder;
use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, Transaction};
use tokio::sync::{mpsc, oneshot};

use super::files::day_file;
use super::{ENCODING, KEY_VERSION, Op, Store, Write, time_text};
use crate::{Entry, Kind, Meta, NewSession, SessionId};

/// The most changes in one transaction. A quiet log writes each change as it comes.
const BATCH: usize = 256;

/// Where the writer left off, by session. Forgetting it is safe: it is read again from the files.
#[derive(Default)]
pub(super) struct Known(HashMap<SessionId, Place>);

struct Place {
    file: String,
    last_seq: i64,
}

impl Known {
    /// Memory for about a day of busy traffic. Beyond it everything is forgotten at once.
    const MAX: usize = 50_000;

    pub fn forget_all(&mut self) {
        self.0.clear();
    }
}

/// Runs until the log is closed and its queue is empty. A flush is answered after the batch it came
/// in, so it covers everything queued before it.
pub(super) async fn run(store: Store, mut queue: mpsc::Receiver<Op>) {
    let mut batch = Vec::with_capacity(BATCH);
    loop {
        if queue.recv_many(&mut batch, BATCH).await == 0 {
            return;
        }

        let mut waiting: Vec<oneshot::Sender<()>> = Vec::new();
        let mut is_closing = false;
        let mut changes = Vec::with_capacity(batch.len());
        for op in batch.drain(..) {
            match op {
                Op::Flush(written) => waiting.push(written),
                Op::Close => {
                    queue.close();
                    is_closing = true;
                }
                change => changes.push(change),
            }
        }

        let count = changes.len();
        if let Err(error) = store.write_batch(changes).await {
            tracing::error!(%error, count, "a batch of the session log was not written");
        }
        for written in waiting {
            let _ = written.send(());
        }
        if is_closing && queue.is_empty() {
            return;
        }
    }
}

/// One transaction on the catalog and one on each file a batch touches.
struct Batch<'a> {
    store: &'a Store,
    known: &'a mut Known,
    catalog: Transaction<'static>,
    files: HashMap<String, Transaction<'static>>,
}

impl Store {
    async fn write_batch(&self, ops: Vec<Op>) -> Result<()> {
        if ops.is_empty() {
            return Ok(());
        }
        // Compressing and encrypting is the expensive part, so it happens before the locks...
        let sealer = self.0.sealer.clone();
        let ops: Vec<(Op, Option<Vec<u8>>)> = tokio::task::spawn_blocking(move || {
            ops.into_iter()
                .map(|op| {
                    let sealed = match &op {
                        Op::Write {
                            write: Write::Entry(entry),
                            ..
                        } if !entry.body.is_empty() => Some(sealer.seal(&compress(&entry.body))),
                        _ => None,
                    };
                    (op, sealed)
                })
                .collect()
        })
        .await?;

        let mut known = self.0.known.lock().await;
        if known.0.len() > Known::MAX {
            known.forget_all();
        }
        let written = self.write_all(&mut known, ops).await;
        if written.is_err() {
            known.forget_all();
        }
        written
    }

    async fn write_all(&self, known: &mut Known, ops: Vec<(Op, Option<Vec<u8>>)>) -> Result<()> {
        let mut batch = Batch {
            store: self,
            known,
            catalog: self.0.catalog.begin().await?,
            files: HashMap::new(),
        };
        for (op, sealed) in ops {
            match op {
                Op::Start { id, session, at } => batch.start(id, &session, at).await?,
                Op::Write { id, step, write } => batch.write(&id, step, write, sealed).await?,
                Op::Flush(_) | Op::Close => {}
            }
        }

        // The files first: an entry without its catalog row is found again by the next write, a
        // catalog row without entries is a session that shows nothing...
        for (_, file) in batch.files {
            file.commit().await?;
        }
        batch.catalog.commit().await
    }
}

impl Batch<'_> {
    async fn start(&mut self, id: SessionId, session: &NewSession, at: Timestamp) -> Result<()> {
        let file = day_file(id.day());
        self.insert_header(&id, &file, session, at).await?;
        self.known.0.insert(id, Place { file, last_seq: 0 });
        Ok(())
    }

    async fn write(&mut self, id: &SessionId, step: i64, write: Write, sealed: Option<Vec<u8>>) -> Result<()> {
        let file = self.place(id).await?;
        match write {
            Write::Entry(entry) => self.append(id, &file, step, entry, sealed).await,
            write => self.touch(id, &file, step, write).await,
        }
    }

    /// The file a session is in. The first write to a session this process has not seen makes sure
    /// that it has a header, and reads where its entries end.
    ///
    /// The catalog is asked first, because an old session's entries may be in the archive by now.
    /// The header is for a session whose start was lost: its entries stay readable. It has an empty
    /// principal, which is nobody's, so no client can continue it.
    async fn place(&mut self, id: &SessionId) -> Result<String> {
        if let Some(place) = self.known.0.get(id) {
            return Ok(place.file.clone());
        }

        let session = id.as_str();
        let archived = db::query!(self.catalog, "SELECT file FROM sessions WHERE id = {session}")
            .scalar::<String>()
            .await?;
        let file = archived.unwrap_or_else(|| day_file(id.day()));
        let unknown = NewSession {
            kind: Kind::Shopping,
            principal: String::new(),
            client_id: String::new(),
            organization_id: 0,
        };
        self.insert_header(id, &file, &unknown, Timestamp::now()).await?;

        let tx = self.file(&file).await?;
        let last_seq = db::query!(
            tx,
            "SELECT coalesce(max(seq), 0) FROM entries WHERE session_id = {session}"
        )
        .scalar::<i64>()
        .await?
        .unwrap_or(0);
        self.known.0.insert(
            id.clone(),
            Place {
                file: file.clone(),
                last_seq,
            },
        );
        Ok(file)
    }

    async fn file(&mut self, file: &str) -> Result<&mut Transaction<'static>> {
        if !self.files.contains_key(file) {
            let tx = self.store.0.files.open(file).await?.begin().await?;
            self.files.insert(file.to_owned(), tx);
        }
        Ok(self.files.get_mut(file).expect("the transaction was just opened"))
    }

    /// Writes the session's row to the catalog and to its file, where it is not there yet.
    async fn insert_header(&mut self, id: &SessionId, file: &str, session: &NewSession, at: Timestamp) -> Result<()> {
        let day = id.day().to_string();
        let (id, kind, at) = (id.as_str(), session.kind.as_str(), time_text(at));
        let NewSession {
            principal,
            client_id,
            organization_id,
            ..
        } = session;
        db::query!(
            self.catalog,
            "INSERT OR IGNORE INTO sessions
                 (id, day, file, kind, status, principal, client_id, organization_id, started_at, last_at)
             VALUES ({id}, {day}, {file}, {kind}, 'in_progress', {principal}, {client_id}, {organization_id}, {at}, {at})"
        )
        .insert()
        .await?;
        let tx = self.file(file).await?;
        db::query!(
            tx,
            "INSERT OR IGNORE INTO sessions
                 (id, kind, status, principal, client_id, organization_id, started_at, last_at)
             VALUES ({id}, {kind}, 'in_progress', {principal}, {client_id}, {organization_id}, {at}, {at})"
        )
        .insert()
        .await?;
        Ok(())
    }

    /// Adds an entry under the session's next number, and its supplier and size to both rows.
    async fn append(
        &mut self,
        id: &SessionId,
        file: &str,
        step: i64,
        entry: Entry,
        sealed: Option<Vec<u8>>,
    ) -> Result<()> {
        let place = self.known.0.get_mut(id).expect("the session's place was just read");
        place.last_seq += 1;
        let seq = place.last_seq;

        let id = id.as_str();
        let at = time_text(entry.at);
        let kind = entry.kind.as_str();
        let (size, status) = (i64::try_from(entry.size)?, i64::from(entry.status));
        let is_truncated = i64::from(entry.is_truncated);
        let meta = json_text(&entry.meta)?;
        let (encoding, key_version) = if sealed.is_some() {
            (ENCODING, KEY_VERSION)
        } else {
            ("", 0)
        };
        let stored = i64::try_from(sealed.as_ref().map_or(0, Vec::len))?;
        let Entry {
            name,
            supplier,
            duration_ms,
            content_type,
            ..
        } = entry;

        let tx = self.file(file).await?;
        db::query!(
            tx,
            "INSERT INTO entries
                 (session_id, seq, step, at, kind, name, supplier, status, duration_ms, content_type, size, truncated,
                  meta, encoding, key_version, body)
             VALUES ({id}, {seq}, {step}, {at}, {kind}, {name}, {supplier}, {status}, {duration_ms}, {content_type},
                     {size}, {is_truncated}, {meta}, {encoding}, {key_version}, {sealed})"
        )
        .insert()
        .await?;

        for tx in self.headers(file).await? {
            db::query!(
                tx,
                "UPDATE sessions SET bytes = bytes + {stored}, last_at = max(last_at, {at}) WHERE id = {id}"
            )
            .update()
            .await?;
            if supplier.is_empty() {
                continue;
            }
            let codes = db::query!(tx, "SELECT supplier_codes FROM sessions WHERE id = {id}")
                .scalar::<String>()
                .await?
                .unwrap_or_default();
            if let Some(codes) = with_code(&codes, &supplier) {
                db::query!(tx, "UPDATE sessions SET supplier_codes = {codes} WHERE id = {id}")
                    .update()
                    .await?;
            }
        }
        Ok(())
    }

    /// Changes the session's rows. `steps` and `last_at` only grow, because two requests of one
    /// session can overlap. A summary is merged field by field, and the first booking stays the
    /// session's.
    async fn touch(&mut self, id: &SessionId, file: &str, step: i64, write: Write) -> Result<()> {
        let id = id.as_str();
        if let Write::Link {
            itinerary_id,
            relation,
            at,
        } = &write
        {
            let (relation, at) = (relation.as_str(), time_text(*at));
            db::query!(
                self.catalog,
                "INSERT OR IGNORE INTO booking_links (itinerary_id, session_id, relation, at)
                 VALUES ({itinerary_id}, {id}, {relation}, {at})"
            )
            .insert()
            .await?;
        }

        for tx in self.headers(file).await? {
            match &write {
                Write::Kind(kind) => {
                    let kind = kind.as_str();
                    db::query!(tx, "UPDATE sessions SET kind = {kind} WHERE id = {id}")
                        .update()
                        .await?;
                }
                Write::Finish { succeeded, at } => {
                    let status = if *succeeded { "ok" } else { "error" };
                    let at = time_text(*at);
                    db::query!(
                        tx,
                        "UPDATE sessions SET status = {status}, steps = max(steps, {step}), last_at = max(last_at, {at})
                         WHERE id = {id}"
                    )
                    .update()
                    .await?;
                }
                Write::Link { itinerary_id, .. } => {
                    db::query!(
                        tx,
                        "UPDATE sessions SET itinerary_id = {itinerary_id} WHERE id = {id} AND itinerary_id = ''"
                    )
                    .update()
                    .await?;
                }
                Write::Summary(fields) => {
                    let summary = db::query!(tx, "SELECT summary FROM sessions WHERE id = {id}")
                        .scalar::<String>()
                        .await?
                        .unwrap_or_default();
                    let mut summary: Meta = serde_json::from_str(&summary).unwrap_or_default();
                    summary.extend(fields.clone());
                    let summary = json_text(&summary)?;
                    db::query!(tx, "UPDATE sessions SET summary = {summary} WHERE id = {id}")
                        .update()
                        .await?;
                }
                Write::Entry(_) => unreachable!("entries are appended"),
            }
        }
        Ok(())
    }

    /// The two copies of a session's row.
    async fn headers(&mut self, file: &str) -> Result<[&mut Transaction<'static>; 2]> {
        self.file(file).await?;
        let file = self.files.get_mut(file).expect("the transaction was just opened");
        Ok([&mut self.catalog, file])
    }
}

fn compress(body: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    encoder
        .write_all(body)
        .and_then(|()| encoder.finish())
        .expect("writing to memory cannot fail")
}

fn json_text(fields: &Meta) -> Result<String> {
    Ok(String::from_utf8(json::to_vec(fields)?)?)
}

/// The sorted, comma-separated codes with one more, or `None` when it is there already.
fn with_code(codes: &str, code: &str) -> Option<String> {
    let mut codes: Vec<&str> = codes.split(',').filter(|code| !code.is_empty()).collect();
    if codes.contains(&code) {
        return None;
    }
    codes.push(code);
    codes.sort_unstable();
    Some(codes.join(","))
}
