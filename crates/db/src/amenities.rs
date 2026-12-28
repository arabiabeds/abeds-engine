//! Amenity names, out of the documents the suppliers' content was stored as and out of the
//! dictionary (`own_portal.amenity_defs`) that replaces them room by room.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, PoisonError, RwLock};

use abeds_foundation::decode::decode;
use laravel::Result;
use laravel::db;
use serde::Deserialize;

use crate::text_array::TextArray;

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct Entry {
    /// An id of the wrong type makes the document unreadable, also where nobody asks for it, as in Go.
    id: String,
    pub name: String,
}

/// The names in a stored document, sorted: a list of entries, or entries by their code. A document
/// of another shape, or with one unreadable entry, has none.
pub(crate) fn names(document: &str) -> Vec<Arc<str>> {
    let document = document.trim_start();
    let entries: Vec<Entry> = match document.as_bytes().first() {
        Some(b'[') => decode(document.as_bytes()).unwrap_or_default(),
        Some(b'{') => decode::<BTreeMap<String, Entry>>(document.as_bytes())
            .unwrap_or_default()
            .into_values()
            .collect(),
        _ => Vec::new(),
    };
    sorted(entries.iter().map(|entry| Arc::from(entry.name.trim())))
}

/// The same document as names by the supplier's code. An entry without a code of its own goes by its
/// key or its place in the list.
pub(crate) fn by_code(document: &str) -> BTreeMap<String, String> {
    let document = document.trim_start();
    let entries: Vec<(String, Entry)> = match document.as_bytes().first() {
        Some(b'[') => {
            let entries: Vec<Entry> = decode(document.as_bytes()).unwrap_or_default();
            let places = (0..).map(|place: usize| place.to_string());
            places.zip(entries).collect()
        }
        Some(b'{') => decode::<BTreeMap<String, Entry>>(document.as_bytes())
            .unwrap_or_default()
            .into_iter()
            .collect(),
        _ => Vec::new(),
    };
    let entries = entries.into_iter().filter_map(|(key, entry)| {
        let name = entry.name.trim();
        let code = if entry.id.is_empty() { key } else { entry.id };
        (!name.is_empty()).then(|| (code, name.to_owned()))
    });
    entries.collect()
}

fn sorted(names: impl Iterator<Item = Arc<str>>) -> Vec<Arc<str>> {
    let mut names: Vec<_> = names.filter(|name| !name.is_empty()).collect();
    names.sort_unstable();
    names
}

/// The names behind the ids a converted room holds. Keep one per process: an entry never changes, so
/// each is read once, and all rooms share its text.
#[derive(Default)]
pub struct AmenityDictionary {
    /// `None` for an entry that cannot be read.
    names: RwLock<HashMap<i32, Option<Arc<str>>>>,
}

impl AmenityDictionary {
    /// Those of `ids` that [`learn`](Self::learn) still has to read, each once.
    ///
    /// It is a step of its own because a future that keeps the iterator cannot move to another
    /// thread, and with it no search that waits for it.
    pub(crate) fn unknown(&self, ids: impl Iterator<Item = i32>) -> Vec<i32> {
        let known = self.names.read().unwrap_or_else(PoisonError::into_inner);
        let mut unknown: Vec<i32> = ids.filter(|id| !known.contains_key(id)).collect();
        unknown.sort_unstable();
        unknown.dedup();
        unknown
    }

    /// Reads these entries.
    pub(crate) async fn learn(&self, unknown: Vec<i32>) -> Result<()> {
        #[derive(db::FromRow)]
        struct Row {
            id: i32,
            element: String,
        }

        if unknown.is_empty() {
            return Ok(());
        }
        let unknown: Vec<String> = unknown.iter().map(i32::to_string).collect();
        let unknown = TextArray(&unknown);
        let rows: Vec<Row> = db::query!(
            "SELECT id, element::text AS element FROM own_portal.amenity_defs WHERE id = ANY({unknown}::int[])"
        )
        .select_as()
        .await?;

        let mut names = self.names.write().unwrap_or_else(PoisonError::into_inner);
        names.extend(rows.into_iter().map(|row| {
            let entry = decode::<Entry>(row.element.as_bytes()).ok();
            (row.id, entry.map(|entry| Arc::from(entry.name.trim())))
        }));
        Ok(())
    }

    /// The names of `ids`, sorted. One unknown or unreadable entry leaves the room without any.
    pub(crate) fn names(&self, ids: &[i32]) -> Vec<Arc<str>> {
        let known = self.names.read().unwrap_or_else(PoisonError::into_inner);
        let names: Option<Vec<_>> = ids.iter().map(|id| known.get(id)?.clone()).collect();
        sorted(names.unwrap_or_default().into_iter())
    }
}
