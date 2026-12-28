//! Hotel matching against the decisions the Go service recorded.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use abeds_matching::geo::{CoordKey, Point};
use abeds_matching::room_list::{ListedRoom, parse_rooms};
use abeds_matching::{
    Building, Candidate, Catalogue, CityPairs, CitySpellings, Cluster, PageEvidence, PlaceRef, PlaceSource,
    PlaceStatus, Score, Scorer, Shortlist, Vocabulary,
};
use serde::Deserialize;

use super::page::{hex_float, read_json};

#[derive(Default, Deserialize)]
#[serde(default)]
struct RecordedPage {
    sources: Vec<RecordedCandidate>,
    shared_phones: Vec<String>,
    suspect_coords: Vec<(i64, i64)>,
    city_pairs: Vec<RecordedCityPair>,
    generic_images: Vec<u64>,
    images: HashMap<String, Option<Vec<u64>>>,
    places: HashMap<String, Option<Vec<RecordedPlace>>>,
    buildings: HashMap<String, RecordedBuilding>,
    rooms: HashMap<String, Option<Vec<RecordedRoom>>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RecordedCandidate {
    id: String,
    property: String,
    supplier: String,
    name: String,
    city: String,
    country: String,
    postal: String,
    address: String,
    lat: f64,
    lng: f64,
    star: f64,
    phone: String,
    giata: String,
    codes: BTreeMap<String, String>,
    refs: BTreeMap<String, String>,
    counterparts: Option<Vec<RecordedCandidate>>,
}

#[derive(Deserialize)]
struct RecordedCityPair {
    a: String,
    b: String,
    hotels: u64,
}

#[derive(Deserialize)]
struct RecordedPlace {
    source: String,
    place_id: String,
    rank: u32,
    status: String,
}

#[derive(Deserialize)]
struct RecordedBuilding {
    source: String,
    building_id: String,
    complex: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RecordedRoom {
    name: String,
    max_occupancy: u32,
    area_sq_m: f64,
}

struct Page {
    /// Each hotel with what it could be.
    hotels: Vec<(Cluster, Vec<Cluster>)>,
    vocabulary: Vocabulary,
    catalogue: Catalogue,
    evidence: PageEvidence,
}

impl Page {
    fn read(directory: &Path, name: &str) -> Self {
        let mut page: RecordedPage = read_json(directory, name);
        let hotel = |mut source: RecordedCandidate| {
            let counterparts = source.counterparts.take().unwrap_or_default();
            (cluster(source), counterparts.into_iter().map(cluster).collect())
        };
        let hotels: Vec<(Cluster, Vec<Cluster>)> = page.sources.drain(..).map(hotel).collect();
        let mut vocabulary = Vocabulary::default();
        for (source, counterparts) in &hotels {
            for Cluster { anchor, .. } in [source].into_iter().chain(counterparts) {
                vocabulary.add(&anchor.name, &anchor.city);
            }
        }
        Self {
            vocabulary,
            catalogue: page.catalogue(),
            evidence: page.evidence(),
            hotels,
        }
    }

    fn scorer(&self) -> Scorer<'_> {
        Scorer {
            vocabulary: Some(&self.vocabulary),
            catalogue: Some(&self.catalogue),
            evidence: Some(&self.evidence),
            ..Scorer::default()
        }
    }
}

impl RecordedPage {
    fn catalogue(&self) -> Catalogue {
        let spellings = |pair: &RecordedCityPair| CitySpellings {
            a: pair.a.clone(),
            b: pair.b.clone(),
            hotels: pair.hotels,
        };
        let key = |&(latitude, longitude): &(i64, i64)| CoordKey { latitude, longitude };
        Catalogue {
            shared_phones: self.shared_phones.iter().cloned().collect(),
            suspect_coords: self.suspect_coords.iter().map(key).collect(),
            city_pairs: CityPairs::learn(&self.city_pairs.iter().map(spellings).collect::<Vec<_>>()),
            generic_images: self.generic_images.iter().copied().collect(),
        }
    }

    fn evidence(self) -> PageEvidence {
        PageEvidence {
            images: lists(self.images, |hash| hash),
            places: lists(self.places, place),
            buildings: self
                .buildings
                .into_iter()
                .map(|(id, recorded)| (id, building(recorded)))
                .collect(),
            rooms: lists(self.rooms, |room| ListedRoom {
                name: room.name,
                max_occupancy: room.max_occupancy,
                area_sq_m: room.area_sq_m,
            })
            .into_iter()
            .map(|(id, rooms)| (id, parse_rooms(&rooms)))
            .collect(),
        }
    }
}

fn lists<T, U>(recorded: HashMap<String, Option<Vec<T>>>, read: fn(T) -> U) -> HashMap<String, Vec<U>> {
    let list = |(id, list): (String, Option<Vec<T>>)| (id, list.unwrap_or_default().into_iter().map(read).collect());
    recorded.into_iter().map(list).collect()
}

/// The recorded hotels have one property each.
fn cluster(recorded: RecordedCandidate) -> Cluster {
    Cluster {
        anchor: candidate(recorded),
        others: Vec::new(),
    }
}

fn candidate(recorded: RecordedCandidate) -> Candidate {
    Candidate {
        hotel_id: recorded.id,
        property_id: recorded.property,
        supplier: recorded.supplier,
        name: recorded.name,
        city: recorded.city,
        country_code: recorded.country,
        postal_code: recorded.postal,
        address: recorded.address,
        position: Point::new(recorded.lat, recorded.lng),
        star_rating: recorded.star,
        phone: recorded.phone,
        giata_code: recorded.giata,
        external_codes: recorded.codes,
        source_refs: recorded.refs,
    }
}

fn place(recorded: RecordedPlace) -> PlaceRef {
    PlaceRef {
        source: match recorded.source.as_str() {
            "google" => PlaceSource::Google,
            "overture" => PlaceSource::Overture,
            other => panic!("unknown place source {other}"),
        },
        status: match recorded.status.as_str() {
            "confident" => PlaceStatus::Confident,
            "ambiguous" => PlaceStatus::Ambiguous,
            "ranked" => PlaceStatus::Ranked,
            other => panic!("unknown place status {other}"),
        },
        place_id: recorded.place_id,
        rank: recorded.rank,
    }
}

fn building(recorded: RecordedBuilding) -> Building {
    Building {
        source: recorded.source,
        id: recorded.building_id,
        complex: recorded.complex,
    }
}

/// Every pair of a page as the Go golden test prints it: among the source's counterparts with
/// everything the page knows, and every fourth pair also on its own with the weights alone.
pub fn lines(directory: &Path, name: &str) -> Vec<String> {
    let page = Page::read(directory, name);
    let (scorer, plain) = (page.scorer(), Scorer::default());
    let mut lines = Vec::new();
    let mut scored = 0;
    for (Cluster { anchor: source, .. }, counterparts) in &page.hotels {
        for (target, among) in scores(&scorer, source, counterparts) {
            if refused(source, target) {
                lines.push(format!("{} {} rejected", source.hotel_id, target.hotel_id));
                continue;
            }
            lines.push(line(source, target, "among", &among));
            if scored % 4 == 0 {
                lines.push(line(source, target, "plain", &plain.score(source, target)));
            }
            scored += 1;
        }
    }
    lines
}

fn scores<'c>(
    scorer: &Scorer<'c>,
    source: &'c Candidate,
    counterparts: &'c [Cluster],
) -> impl Iterator<Item = (&'c Candidate, Score)> {
    let anchors: Vec<&Candidate> = counterparts.iter().map(|cluster| &cluster.anchor).collect();
    let scores = scorer.score_all(source, &anchors);
    anchors.into_iter().zip(scores)
}

fn refused(source: &Candidate, target: &Candidate) -> bool {
    source.hotel_id == target.hotel_id || !source.supplier.is_empty() && source.supplier == target.supplier
}

fn line(source: &Candidate, target: &Candidate, kind: &str, score: &Score) -> String {
    let fired: Vec<&str> = score.fired.iter().map(|signal| signal.label()).collect();
    format!(
        "{} {} {kind} total={} name={} addr={} dist={} fired={}",
        source.hotel_id,
        target.hotel_id,
        hex_float(score.total),
        hex_float(score.name),
        hex_float(score.address.unwrap_or(-1.0)),
        hex_float(score.distance_m.unwrap_or(0.0)),
        fired.join(",")
    )
}

/// Checks that every pair worth deciding on is proposed, the best of a hotel first, and no other one.
pub fn assert_proposals_match_scores(directory: &Path, name: &str) {
    const THRESHOLD: f64 = 0.5;
    let page = Page::read(directory, name);
    let scorer = page.scorer();
    let mut proposed = 0;
    for (source, counterparts) in &page.hotels {
        let scores = scores(&scorer, &source.anchor, counterparts);
        let worthwhile = scores.filter(|(target, score)| !refused(&source.anchor, target) && score.total >= THRESHOLD);
        let mut expected: Vec<(&str, Score)> = worthwhile
            .map(|(target, score)| (target.hotel_id.as_str(), score))
            .collect();
        expected.sort_by(|(a, x), (b, y)| y.total.total_cmp(&x.total).then(a.cmp(b)));

        let list = Shortlist {
            source,
            counterparts: counterparts.iter().collect(),
        };
        let proposals = list.proposals(&scorer, |_, score| score >= THRESHOLD);
        let found = proposals.iter().map(|pair| (pair.target.hotel_id(), &pair.score));
        assert!(found.eq(expected.iter().map(|(target, score)| (*target, score))));
        proposed += proposals.len();
    }
    assert!(proposed > 0);
}
