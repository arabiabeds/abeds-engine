//! The photos of hotels at our own address, so that a partner does not learn from whom they are.
//!
//! ```text
//! /cdn/v1/images/{signature}/{name}   -> Photos::open
//!   visitors   is the address on the list?   everybody is counted
//!   links      have we made this link?       nobody can have us fetch something else
//!   folder     do we have the photo?
//!   source     fetch it, once for all who wait
//!   PLACEHOLDER                              so that no client shows a broken picture
//! ```
//!
//! The links are made by `abeds_foundation::image_links`. The Go service signs with the same key and has a folder of its
//! own, so each of the two can serve what the other has named.

mod folder;
mod kind;
mod source;
mod visitors;

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use abeds_db::to_the_end;
use abeds_foundation::image_links::ImageLinks;
use abeds_foundation::shelf::Shelf;
use abeds_webhooks::Network;
use futures_util::FutureExt as _;
use futures_util::future::{BoxFuture, Shared};
use jiff::{SignedDuration, Timestamp};

pub use self::folder::Tidied;
use self::folder::{Folder, Kept, Key};
use self::source::{Found, Source};
use self::visitors::{Outcome, Visitors};

/// A grey picture of 800 by 600, so that the page of a client keeps its shape.
pub const PLACEHOLDER: &[u8] = include_bytes!("placeholder.png");

/// How long a supplier's host is not asked again for a photo it does not have, and how many of those are remembered.
const GONE_FOR: SignedDuration = SignedDuration::from_hours(1);
const MOST_GONE: usize = 50_000;

/// A photo as a client gets it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Photo {
    pub path: PathBuf,
    /// Such as `image/jpeg`.
    pub mime: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opened {
    Photo(Photo),
    /// The supplier has no such photo any more, or does not answer. The client gets the [`PLACEHOLDER`].
    Missing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The address is not on the list.
    NotAllowed,
    /// The link is not one of ours.
    NoSuchPhoto,
}

/// What came of a request to a supplier's host, for everybody who waits for it. `None` when there is no photo.
type Fetch = Shared<BoxFuture<'static, Option<Kept>>>;

pub struct Photos {
    links: ImageLinks,
    visitors: Visitors,
    folder: Folder,
    source: Source,
    fetches: Mutex<HashMap<Key, Fetch>>,
    gone: Shelf<()>,
}

impl Photos {
    /// `room` is how many bytes the photos in the folder may take together. Nobody is let in before the
    /// [list](Self::reload_visitors) is read.
    pub fn new(links: ImageLinks, folder: PathBuf, room: u64, network: Network) -> std::io::Result<Self> {
        Ok(Self {
            links,
            visitors: Visitors::default(),
            folder: Folder::open(folder, room)?,
            source: Source::new(network),
            fetches: Mutex::default(),
            gone: Shelf::new(MOST_GONE),
        })
    }

    /// The photo that a link names by its last two parts.
    pub async fn open(self: &Arc<Self>, address: IpAddr, signature: &str, name: &str) -> Result<Opened, Refusal> {
        let visitor = self.visitors.visitor(address);
        let count = |outcome, bytes| self.visitors.count(visitor, outcome, bytes, Timestamp::now());
        if visitor.range_id.is_none() {
            count(Outcome::Denied, 0);
            return Err(Refusal::NotAllowed);
        }
        let Some(source) = self.links.open(signature, name) else {
            count(Outcome::Invalid, 0);
            return Err(Refusal::NoSuchPhoto);
        };

        let key = Key::of(&source);
        let (outcome, kept) = match self.folder.find(key).await {
            Some(kept) => (Outcome::Hit, Some(kept)),
            None if self.gone.get(&key.name(), "", Timestamp::now()).is_some() => (Outcome::Miss, None),
            None => (Outcome::Miss, self.fetch(key, source).await),
        };
        let Some(Kept { path, kind, size }) = kept else {
            count(Outcome::Fallback, PLACEHOLDER.len() as u64);
            return Ok(Opened::Missing);
        };
        count(outcome, size);
        Ok(Opened::Photo(Photo {
            path,
            mime: kind.mime(),
        }))
    }

    /// Reads the list of the addresses that may load photos again.
    pub async fn reload_visitors(&self) -> abeds_db::Result<()> {
        self.visitors.reload().await
    }

    /// Writes down how much was loaded since the last time.
    pub async fn write_counters(&self) -> abeds_db::Result<()> {
        self.visitors.write_down().await
    }

    /// Makes room in the folder when the photos take more than they may.
    pub async fn tidy(&self) -> std::io::Result<Tidied> {
        self.folder.tidy().await
    }

    /// Fetches a photo once, however many wait for it. It goes on when all of them have left: the next one will want it.
    fn fetch(self: &Arc<Self>, key: Key, source: String) -> Fetch {
        let mut fetches = self.fetches.lock().unwrap_or_else(PoisonError::into_inner);
        let fetch = fetches.entry(key).or_insert_with(|| {
            let photos = Arc::clone(self);
            let work = async move {
                // Made in here, because a server that stops drops new work at once, and the end of this takes the lock.
                let running = Running { photos, key };
                running.photos.fetch_now(key, &source).await
            };
            to_the_end(work).map(|fetched| fetched.ok().flatten()).boxed().shared()
        });
        fetch.clone()
    }

    async fn fetch_now(&self, key: Key, source: &str) -> Option<Kept> {
        match self.source.fetch(source, &self.folder, key).await {
            Ok(Found::Photo(kept)) => Some(kept),
            Ok(Found::Nothing(why)) => {
                tracing::debug!(source, why, "a supplier does not have a photo any more");
                let now = Timestamp::now();
                self.gone.keep(key.name(), "", now + GONE_FOR, (), now);
                None
            }
            Err(error) => {
                tracing::warn!(source, %error, "a photo could not be fetched");
                None
            }
        }
    }
}

/// A photo that is being fetched. When that ends, however it does, the next request looks into the folder again.
struct Running {
    photos: Arc<Photos>,
    key: Key,
}

impl Drop for Running {
    fn drop(&mut self) {
        let mut fetches = self.photos.fetches.lock().unwrap_or_else(PoisonError::into_inner);
        fetches.remove(&self.key);
    }
}
