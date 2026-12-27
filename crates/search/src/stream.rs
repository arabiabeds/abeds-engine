//! What changed between two pages of a streamed search.
//!
//! A stream makes a new page whenever suppliers have answered and sends only what is different from
//! the page its client has. [`SentPage`] remembers that page as one number per hotel, not as built
//! hotels, so a stream holds nothing but its offers.
//!
//! The client keeps the hotels by id. Applying every [`Changes`] in turn gives it the hotels of the
//! last page, in its order.

use std::hash::{DefaultHasher, Hasher};
use std::io;

use hashbrown::HashMap;
use serde::Serialize;

use crate::Text;
use crate::answer::Hotel;

/// The page a client has. A new stream starts with an empty one.
#[derive(Default)]
pub struct SentPage {
    /// The id and the content's fingerprint of every hotel, in the order of the page.
    hotels: Vec<(Text, u64)>,
}

/// What turns the page a client has into the new one.
pub struct Changes<'p, 'a> {
    /// New hotels and those that differ in anything the client can see, in the order of the page.
    pub hotels: Vec<&'p Hotel<'a>>,
    /// Hotels that left the page. That is not only a hotel without offers: a better one can push it
    /// off a full page.
    pub removed: Vec<Text>,
    /// The whole new page.
    pub order: Vec<&'a str>,
}

impl SentPage {
    /// Compares `page` with the page sent before and takes its place.
    ///
    /// Call it for a page that is really sent. A client that reads slowly gets several pages as one,
    /// and the changes must then count from the last page it got.
    pub fn send<'p, 'a>(&mut self, page: &'p [Hotel<'a>]) -> Changes<'p, 'a> {
        let new: Vec<(Text, u64)> = page
            .iter()
            .map(|hotel| (hotel.property_id.into(), fingerprint(hotel)))
            .collect();
        let old = std::mem::replace(&mut self.hotels, new);

        let before: HashMap<&str, u64> = old.iter().map(|(id, print)| (&**id, *print)).collect();
        let printed = page.iter().zip(&self.hotels);
        let changed = printed.filter(|(_, (id, print))| before.get(&**id) != Some(print));
        let hotels = changed.map(|(hotel, _)| hotel).collect();
        let order: Vec<&str> = page.iter().map(|hotel| hotel.property_id).collect();
        drop(before);
        let removed = old.into_iter().map(|(id, _)| id).filter(|id| !order.contains(&&**id));
        Changes {
            hotels,
            removed: removed.collect(),
            order,
        }
    }
}

/// A number that differs when the client would see a difference. It is taken from the hotel as it is
/// written into an answer. Two different contents share one with a chance of 1 in 2^64.
fn fingerprint(hotel: &Hotel) -> u64 {
    struct Writer(DefaultHasher);

    impl io::Write for Writer {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.write(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let mut writer = Writer(DefaultHasher::new());
    hotel
        .serialize(&mut serde_json::Serializer::new(&mut writer))
        .expect("a hotel is plain data and the writer takes everything");
    writer.0.finish()
}
