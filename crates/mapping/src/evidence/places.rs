//! The place on a map that a property is. Two records that are one place are one hotel.
//!
//! On the open map we look for it ourselves, among the places around the property. Google is asked for the name and the
//! city, and answers with places in an order of its own.

use std::collections::HashMap;
use std::io::BufRead;

use abeds_db::open_places::{self, Match, Neighbour, Place, Raw, Subject};
use abeds_db::{Error, Result};
use abeds_matching::geo::Point;
use abeds_matching::{LODGING_RADIUS_M, Lodging, PlaceStatus, find_lodging};
use jiff::{SignedDuration, Timestamp};
use laravel::task;
use serde::Serialize;

use super::google::Google;
use super::{Imported, Survey, import};
use crate::csv::Row;

/// How many properties are looked up before something is written down.
const CHUNK: usize = 200;
/// How many searches Google works on at a time.
const AT_ONCE: usize = 5;
/// Google asks us to look an id up again after this time.
const GOOD_FOR: SignedDuration = SignedDuration::from_hours(365 * 24);

const OPEN: &str = "overture";
const GOOGLE: &str = "google";

// What is written down about a property on a map.
const CONFIDENT: &str = "confident";
const AMBIGUOUS: &str = "ambiguous";
const RANKED: &str = "ranked";
const NONE: &str = "none";

/// The columns of the export that are kept as they are.
const EXTRA: [&str; 5] = ["address", "locality", "country", "taxonomy", "license"];

/// The categories of the open map that a hotel can have.
const CATEGORIES: [&str; 20] = [
    "accommodation",
    "apartment_hotel",
    "bed_and_breakfast",
    "cabin",
    "campground",
    "chalet",
    "cottage",
    "guest_house",
    "holiday_rental_home",
    "hostel",
    "hotel",
    "inn",
    "lodge",
    "lodging",
    "motel",
    "private_lodging",
    "resort",
    "ryokan",
    "serviced_apartment",
    "vacation_rental",
];

/// What a job has found, each property counted once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct PlaceTally {
    /// Those that it was asked to look at, also when it has looked at them before.
    pub properties: usize,
    /// One place on the open map is clearly ahead of all others.
    pub confident: usize,
    /// The open map has places that it may be.
    pub ambiguous: usize,
    /// Google has answered.
    pub ranked: usize,
    pub none: usize,
}

/// Reads the lodging out of an export of the open map: `scripts/overture` makes it.
pub async fn import_places(file: impl BufRead, progress: &(dyn Fn(&Imported) + Sync)) -> Result<Imported> {
    let needed = ["id", "name", "lat", "lng"];
    import(
        file,
        &needed,
        place,
        async |places| open_places::import(places).await,
        progress,
    )
    .await
}

/// `None` for a place that is nowhere.
fn place(row: &Row<'_>) -> Option<Place> {
    let (latitude, longitude) = (row.get("lat").parse().ok()?, row.get("lng").parse().ok()?);
    let is_somewhere = Point::new(latitude, longitude).is_some();
    let phones = list(row.get("phones"));
    (is_somewhere && !row.get("id").is_empty()).then(|| Place {
        place_id: row.get("id").to_owned(),
        name: row.get("name").to_owned(),
        latitude,
        longitude,
        phone: phones.first().cloned().unwrap_or_default(),
        website: list(row.get("websites")).into_iter().next().unwrap_or_default(),
        brand: row.get("brand").to_owned(),
        category: row.get("basic_category").to_owned(),
        confidence: row.get("confidence").parse().ok(),
        raw: Raw {
            names: list(row.get("names")),
            phones,
            extra: EXTRA
                .into_iter()
                .map(|column| (column.to_owned(), row.get(column).to_owned()))
                .filter(|(_, value)| !value.is_empty())
                .collect(),
        },
    })
}

/// The export writes several values into one, with a bar between them.
fn list(text: &str) -> Vec<String> {
    let values = text.split('|').map(str::trim);
    values.filter(|value| !value.is_empty()).map(str::to_owned).collect()
}

/// Finds the place of each property on the open map, or at Google when there is one to ask.
///
/// It leaves out those that were looked up after the last import, or at Google in the last year.
pub async fn find_places(
    survey: &Survey,
    google: Option<&Google>,
    progress: &(dyn Fn(&PlaceTally) + Sync),
) -> Result<PlaceTally> {
    let (map, since) = match google {
        Some(_) => (GOOGLE, Timestamp::now() - GOOD_FOR),
        None => {
            let newest = open_places::newest().await?;
            let missing = || Error::msg("there are no places yet: evidence:import-places adds them");
            (OPEN, newest.ok_or_else(missing)?)
        }
    };
    let since = (!survey.again).then_some(since);
    let properties = survey.among.ids().await?;
    let mut tally = PlaceTally {
        properties: properties.len(),
        ..PlaceTally::default()
    };
    for ids in properties.chunks(CHUNK) {
        let left = survey.left(tally.found());
        if left == Some(0) {
            break;
        }
        let subjects = open_places::subjects(map, ids, since, left).await?;
        let matches = match google {
            Some(google) => at_google(google, &subjects).await?,
            None => on_the_open_map(&subjects).await?,
        };
        open_places::replace(map, &matches).await?;
        for best in matches.iter().filter(|found| found.rank <= 1) {
            tally.count(best.status);
        }
        progress(&tally);
    }
    Ok(tally)
}

impl PlaceTally {
    fn found(&self) -> usize {
        self.confident + self.ambiguous + self.ranked + self.none
    }

    fn count(&mut self, status: &str) {
        let counter = match status {
            CONFIDENT => &mut self.confident,
            AMBIGUOUS => &mut self.ambiguous,
            RANKED => &mut self.ranked,
            _ => &mut self.none,
        };
        *counter += 1;
    }
}

async fn on_the_open_map(subjects: &[Subject]) -> Result<Vec<Match>> {
    let ids: Vec<&str> = subjects.iter().map(|subject| subject.property_id.as_str()).collect();
    let mut near: HashMap<String, Vec<Neighbour>> = HashMap::new();
    for place in open_places::near(&ids, LODGING_RADIUS_M).await? {
        near.entry(place.property_id.clone()).or_default().push(place);
    }
    let mut matches = Vec::with_capacity(subjects.len());
    for subject in subjects {
        let near = near.remove(&subject.property_id).unwrap_or_default();
        let near = Vec::from_iter(near.into_iter().filter_map(|place| lodging(subject, place)));
        let Some((status, found)) = find_lodging(&subject.name, &subject.phone, &near) else {
            matches.push(nothing(subject, None));
            continue;
        };
        let status = if status == PlaceStatus::Confident {
            CONFIDENT
        } else {
            AMBIGUOUS
        };
        matches.extend(found.iter().zip(1..).map(|(found, rank)| Match {
            property_id: subject.property_id.clone(),
            place_id: found.place_id.to_owned(),
            rank,
            score: Some(found.score),
            distance_m: Some(found.distance_m),
            query: None,
            status,
        }));
    }
    Ok(matches)
}

/// `None` for a place where nobody can stay.
fn lodging(subject: &Subject, place: Neighbour) -> Option<Lodging> {
    let taxonomy = place.taxonomy.to_lowercase();
    let is_lodging = CATEGORIES.contains(&place.category.as_str())
        || ["lodging", "accommodation"].iter().any(|kind| taxonomy.contains(kind));
    let here = Point::new(subject.latitude, subject.longitude)?;
    let there = Point::new(place.latitude, place.longitude)?;
    let mut names = place.other_names;
    names.insert(0, place.name);
    names.retain(|name| !name.is_empty());
    is_lodging.then(|| Lodging {
        place_id: place.place_id,
        names,
        phones: place.phones,
        distance_m: here.distance_m(there),
    })
}

/// One search that fails ends the job, and nothing of these properties is written down: the next one asks for them again.
async fn at_google(google: &Google, subjects: &[Subject]) -> Result<Vec<Match>> {
    let answers = task::map(subjects, AT_ONCE, async |subject| -> Result<Vec<Match>> {
        let words = [&subject.name, &subject.city, &subject.country_code].map(|word| word.trim());
        let query = Vec::from_iter(words.into_iter().filter(|word| !word.is_empty())).join(", ");
        let position = Point::new(subject.latitude, subject.longitude).map(Point::degrees);
        let ids = google.search(&query, position).await?;
        if ids.is_empty() {
            return Ok(vec![nothing(subject, Some(query))]);
        }
        let matches = ids.into_iter().zip(1..).map(|(place_id, rank)| Match {
            property_id: subject.property_id.clone(),
            place_id,
            rank,
            score: None,
            distance_m: None,
            query: Some(query.clone()),
            status: RANKED,
        });
        Ok(matches.collect())
    });
    Ok(answers.await?.concat())
}

/// Says that a map has no place for a property, so that nobody looks for it again too soon.
fn nothing(subject: &Subject, query: Option<String>) -> Match {
    Match {
        property_id: subject.property_id.clone(),
        place_id: String::new(),
        rank: 0,
        score: None,
        distance_m: None,
        query,
        status: NONE,
    }
}
