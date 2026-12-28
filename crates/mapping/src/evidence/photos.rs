//! The photos of a property. Two records that show the same photos are one hotel.
//!
//! Suppliers buy their photos from the same few sources. So a photo is known again even where nobody writes the name of the
//! hotel alike: by a number, see [`Photo`].

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

use abeds_db::Result;
use abeds_db::photo_hashes::{self, Hashed, Listed};
use laravel::http::client;
use laravel::prelude::*;
use laravel::stream::TryStreamExt as _;
use laravel::task;
use serde::Serialize;
use tokio::sync::Semaphore;

use super::Survey;
use super::google::may_pass;
use super::pace::Pace;
use super::photo::{Photo, Unreadable};

/// How many photos of a property are looked at.
const PHOTOS: usize = 12;
/// How many properties are looked at before something is written down.
const CHUNK: usize = 50;

// The photos lie with our suppliers and the hosts that they pay, so we take it slowly.
const AT_ONCE: usize = 16;
const AT_ONCE_FROM_A_HOST: usize = 4;
const PER_SECOND: u32 = 50;

const MAX_FILE: usize = 5 << 20;
/// How many photos a job knows again when another property has them too. Beyond that it starts over.
const REMEMBERED: usize = 100_000;

/// What the category of a photo says when it is no photo of the hotel.
const LOGO: &str = "logo";

// What became of a photo.
const OK: &str = "ok";
const NOT_THERE: &str = "http_error";
const BROKEN: &str = "decode_error";
const UNSUPPORTED: &str = "unsupported";

/// What a job has done.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct PhotoTally {
    /// Those that it was asked to look at.
    pub properties: usize,
    /// Those of them with photos that nobody has looked at before.
    pub looked_at: usize,
    /// Photos that somebody has looked at before.
    pub known: usize,
    pub downloaded: usize,
    /// Photos by what became of them. One that two properties have counts twice.
    #[serde(flatten)]
    pub photos: BTreeMap<&'static str, usize>,
}

/// Gives the photos of each property their numbers. A photo that somebody has looked at already is left out, also when it
/// did not come: only a survey `again` asks for it once more.
pub async fn hash_photos(survey: &Survey, progress: &(dyn Fn(&PhotoTally) + Sync)) -> Result<PhotoTally> {
    let properties = survey.among.ids().await?;
    let mut tally = PhotoTally {
        properties: properties.len(),
        ..PhotoTally::default()
    };
    let hosts = Hosts::new();
    let mut seen: HashMap<String, Seen> = HashMap::new();
    for ids in properties.chunks(CHUNK) {
        let left = survey.left(tally.looked_at);
        if left == Some(0) {
            break;
        }
        let known = photo_hashes::known(ids, survey.again).await?;
        let known: HashSet<(&str, &str)> = known.iter().map(|(property, url)| (&**property, &**url)).collect();
        let listed = photo_hashes::listed(ids).await?;
        let mut new = Vec::new();
        for photos in listed.chunk_by(|a, b| a.property_id == b.property_id).map(choose) {
            let is_new = |photo: &Listed| !known.contains(&(&*photo.property_id, &*photo.url));
            let (unseen, seen): (Vec<Listed>, Vec<Listed>) = photos.into_iter().partition(is_new);
            tally.known += seen.len();
            if !unseen.is_empty() && left.is_none_or(|left| new.len() < left) {
                new.push(unseen);
            }
        }
        tally.looked_at += new.len();
        let new = new.concat();

        if seen.len() > REMEMBERED {
            seen.clear();
        }
        let urls = new
            .iter()
            .map(|photo| &photo.url)
            .filter(|url| !seen.contains_key(*url));
        let urls: BTreeSet<String> = urls.cloned().collect();
        let looks = task::map(urls, AT_ONCE, async |url| -> Result<(String, Seen)> {
            let seen = hosts.look_at(&url).await;
            Ok((url, seen))
        });
        let looks = looks.await?;
        tally.downloaded += looks.len();
        seen.extend(looks);

        let photos = Vec::from_iter(new.into_iter().map(|photo| {
            let seen = seen[&photo.url];
            *tally.photos.entry(seen.status()).or_default() += 1;
            hashed(photo, seen)
        }));
        photo_hashes::store(&photos).await?;
        progress(&tally);
    }
    Ok(tally)
}

/// The photos of a property that are looked at, each in a small size.
///
/// Those of the house come first, because another supplier has them most likely, and a neighbour has not. After them it is
/// the order of the supplier. A photo that is in the list in two sizes counts once.
fn choose(listed: &[Listed]) -> Vec<Listed> {
    let mut originals = HashSet::new();
    let mut photos: Vec<Listed> = listed
        .iter()
        .filter(|photo| photo.category != LOGO && photo.url.starts_with("http"))
        .map(|photo| Listed {
            url: small(&photo.url),
            ..photo.clone()
        })
        .filter(|photo| originals.insert(original(&photo.url)))
        .collect();
    photos.sort_by_key(|photo| !shows_the_house(&photo.category));
    photos.truncate(PHOTOS);
    photos
}

/// Whether it is a photo of the house or its entrance, or the first one of all, by the number that Expedia has for that.
/// The other suppliers have no such numbers.
fn shows_the_house(category: &str) -> bool {
    matches!(category.parse(), Ok(3 | 10_000..11_000 | 91_000..92_000))
}

/// The address of a photo in some 350 pixels, where we know how its host calls that. It is enough for a number, and a tenth
/// of the bytes.
fn small(url: &str) -> String {
    let host = host(url);
    if host == "i.travelapi.com" {
        // The size is the letter at the end: "…/6f0c2b1a_z.jpg".
        let stem = url.strip_suffix(".jpg").and_then(|stem| {
            let (stem, size) = stem.rsplit_once('_')?;
            (size.len() == 1 && size.bytes().all(|letter| letter.is_ascii_lowercase())).then_some(stem)
        });
        return stem.map_or_else(|| url.to_owned(), |stem| format!("{stem}_b.jpg"));
    }
    if let Some((path, query)) = url.split_once('?')
        && (host.ends_with("agoda.net") || host.ends_with("bstatic.com"))
    {
        let part = |part| if str::starts_with(part, "s=") { "s=350x" } else { part };
        return format!("{path}?{}", Vec::from_iter(query.split('&').map(part)).join("&"));
    }
    url.to_owned()
}

/// What two sizes of one photo have in common in their addresses, once both are [`small`].
fn original(url: &str) -> String {
    let address = url.split_once("://").map_or(url, |(_, address)| address);
    if !host(url).ends_with("worldota.net") {
        return address.to_owned();
    }
    // The size is a folder: "/t/240x240/content/…".
    let is_size = |part: &&str| {
        let sides = part.split_once('x');
        sides.is_some_and(|(width, height)| width.parse::<u32>().is_ok() && height.parse::<u32>().is_ok())
    };
    Vec::from_iter(address.split('/').filter(|part| !is_size(part))).join("/")
}

fn host(url: &str) -> &str {
    let address = url.split_once("://").map_or("", |(_, address)| address);
    address.split(['/', '?', '#']).next().unwrap_or_default()
}

/// What became of a photo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    Photo(Photo),
    Not(&'static str),
}

impl Seen {
    fn status(self) -> &'static str {
        match self {
            Self::Photo(_) => OK,
            Self::Not(reason) => reason,
        }
    }
}

fn hashed(photo: Listed, seen: Seen) -> Hashed {
    let shown = match seen {
        Seen::Photo(photo) => Some(photo),
        Seen::Not(_) => None,
    };
    Hashed {
        property_id: photo.property_id,
        position: photo.position,
        url: photo.url,
        category: photo.category,
        caption: photo.caption,
        status: seen.status(),
        hash: shown.map(|photo| photo.hash.cast_signed()),
        width: shown.and_then(|photo| i32::try_from(photo.width).ok()),
        height: shown.and_then(|photo| i32::try_from(photo.height).ok()),
    }
}

/// The servers that the photos come from. None of them is asked for too many at a time.
struct Hosts {
    pace: Pace,
    turns: Mutex<HashMap<String, Arc<Semaphore>>>,
}

impl Hosts {
    fn new() -> Self {
        Self {
            pace: Pace::new(PER_SECOND),
            turns: Mutex::default(),
        }
    }

    async fn look_at(&self, url: &str) -> Seen {
        let turns = {
            let mut turns = self.turns.lock().unwrap_or_else(PoisonError::into_inner);
            let turns = turns.entry(host(url).to_lowercase());
            turns
                .or_insert_with(|| Arc::new(Semaphore::new(AT_ONCE_FROM_A_HOST)))
                .clone()
        };
        let _turn = turns.acquire().await.expect("nobody closes it");
        self.pace.wait().await;
        let file = match task::timeout(20.seconds(), download(url)).await {
            Ok(Ok(Some(file))) => file,
            Ok(Ok(None)) => return Seen::Not(UNSUPPORTED),
            Ok(Err(_)) | Err(_) => return Seen::Not(NOT_THERE),
        };
        match task::spawn_blocking(move || Photo::read(&file)).await {
            Ok(Ok(photo)) => Seen::Photo(photo),
            Ok(Err(Unreadable::Unsupported)) => Seen::Not(UNSUPPORTED),
            // One file that makes the decoder panic must not end the job.
            Ok(Err(Unreadable::Broken)) | Err(_) => Seen::Not(BROKEN),
        }
    }
}

/// `None` when the file is too large.
async fn download(url: &str) -> Result<Option<Vec<u8>>> {
    let answer = client::get(url)
        // Else some hosts send a format that we cannot read.
        .header("accept", "image/jpeg,image/png")
        .timeout(10.seconds())
        .retry(2, 0.seconds())
        .retry_when(|error, _| may_pass(error))
        .ensure_successful()
        .stream()
        .await?;
    let mut chunks = answer.chunks();
    let mut file = Vec::new();
    while let Some(chunk) = chunks.try_next().await? {
        if file.len() + chunk.len() > MAX_FILE {
            return Ok(None);
        }
        file.extend_from_slice(&chunk);
    }
    Ok(Some(file))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(photos: &[(&str, &str)]) -> Vec<Listed> {
        let photo = |(position, (url, category)): (i32, &(&str, &str))| Listed {
            property_id: "1".into(),
            position,
            url: (*url).into(),
            category: (*category).into(),
            caption: String::new(),
        };
        (0..).zip(photos).map(photo).collect()
    }

    fn chosen(photos: &[(&str, &str)]) -> Vec<(i32, String)> {
        let photos = choose(&listed(photos)).into_iter();
        photos.map(|photo| (photo.position, photo.url)).collect()
    }

    #[test]
    fn one_photo_in_two_sizes_is_looked_at_once_and_in_the_small_one() {
        let photos = [
            ("https://i.travelapi.com/lodging/1/a1_z.jpg", "big"),
            ("https://i.travelapi.com/lodging/1/a1_b.jpg", "thb"),
            ("https://cdn.worldota.net/t/1024x768/content/e7/e7dc.JPEG", "big"),
            ("https://cdn.worldota.net/t/240x240/content/e7/e7dc.JPEG", "thb"),
            ("https://pix8.agoda.net/1/be68.jpg?ce=2&s=2000x", "big"),
            ("https://pix8.agoda.net/1/be68.jpg?ce=2&s=350x", "thb"),
            ("http://photos.example/1.jpg?s=2000x", "big"),
            ("https://photos.example/1.jpg?s=2000x", "big"),
        ];
        let expected = [
            (0, "https://i.travelapi.com/lodging/1/a1_b.jpg"),
            (2, "https://cdn.worldota.net/t/1024x768/content/e7/e7dc.JPEG"),
            (4, "https://pix8.agoda.net/1/be68.jpg?ce=2&s=350x"),
            (6, "http://photos.example/1.jpg?s=2000x"),
        ];
        assert_eq!(chosen(&photos), expected.map(|(at, url)| (at, url.to_owned())));
    }

    #[test]
    fn the_house_comes_first_and_a_logo_not_at_all() {
        let photos = [
            ("https://photos.example/room.jpg", "21001"),
            ("https://photos.example/logo.png", "logo"),
            ("https://photos.example/front.jpg", "91024"),
            ("nothing", "photo"),
            ("https://photos.example/first.jpg", "3"),
        ];
        let places: Vec<i32> = chosen(&photos).into_iter().map(|(at, _)| at).collect();
        assert_eq!(places, [2, 4, 0]);
    }
}
