//! Where the hotels in a list are.
//!
//! A supplier can lose the decimal point of its positions, and the zeros at the end with it. In one column of one file
//! 37942333 then stands for 37.942333, and 3660125 for 36.60125. Nothing in a number tells how to read it, so every way is
//! tried, and our own hotels decide: read rightly, "Güllü Konakları" lies 71 m from a hotel of ours with that name. Read
//! wrongly it lies in the sea.

use std::collections::BTreeMap;

use abeds_matching::Name;
use abeds_matching::geo::Point;
use serde::{Deserialize, Serialize};

use super::file::Listed;
use super::market::Market;

/// How far around a position names are compared, in metres. Suppliers put a resort on the map where its town is.
const AROUND_M: f64 = 12_000.0;
/// How many ways to read a number are tried, from the largest down. Behind these it is less than a degree.
const SCALES: usize = 4;
/// How many ways to read a pair of numbers are tried.
const READINGS: usize = 4;

/// How we know where a hotel is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Anchor {
    /// One of our hotels there has the most similar name.
    CatalogResolved,
    /// There is only one way to read the numbers, so nobody has compared anything.
    SingleReading,
    /// We have no hotel near any of the places that the numbers can mean. It is the first of them.
    Uncorroborated,
    /// We do not know.
    #[default]
    #[serde(rename = "none")]
    Nowhere,
}

/// Finds out where each hotel is, and counts by how we know it.
pub(super) fn anchor(listed: &mut [Listed], market: &Market) -> BTreeMap<Anchor, usize> {
    let mut counts = BTreeMap::new();
    for hotel in listed {
        let (position, anchor) = position(hotel, market);
        (hotel.lat, hotel.lon) = position.map(Point::degrees).unzip();
        hotel.anchor = anchor;
        *counts.entry(anchor).or_default() += 1;
    }
    counts
}

fn position(hotel: &Listed, market: &Market) -> (Option<Point>, Anchor) {
    let readings = readings(hotel.lat_raw, hotel.lon_raw);
    let first = readings.first().copied();
    if readings.len() < 2 {
        let anchor = if first.is_some() {
            Anchor::SingleReading
        } else {
            Anchor::Nowhere
        };
        return (first, anchor);
    }
    let name = Name::new(&hotel.name);
    let mut best: Option<(f64, Point)> = None;
    for reading in readings {
        let around = market
            .near(reading, AROUND_M)
            .map(|(at, _)| market.agreement(&name, at));
        let Some(agreement) = around.reduce(f64::max) else {
            continue;
        };
        if best.is_none_or(|(highest, _)| agreement > highest) {
            best = Some((agreement, reading));
        }
    }
    match best {
        Some((_, position)) => (Some(position), Anchor::CatalogResolved),
        None => (first, Anchor::Uncorroborated),
    }
}

/// The places that two numbers can mean, the likeliest first. There is none near the point where both are 0, because a
/// supplier writes that when it does not know.
fn readings(latitude: f64, longitude: f64) -> Vec<Point> {
    let mut readings: Vec<Point> = Vec::with_capacity(READINGS);
    for latitude in scales(latitude, 90.0) {
        for longitude in scales(longitude, 180.0) {
            let is_nowhere = latitude.abs() < 0.5 && longitude.abs() < 0.5;
            let reading = Point::new(rounded(latitude), rounded(longitude)).filter(|_| !is_nowhere);
            readings.extend(reading.filter(|reading| !readings.contains(reading)));
        }
    }
    readings.truncate(READINGS);
    readings
}

/// The number with its decimal point one, two or more places further left, as far as it can be a degree.
fn scales(number: f64, limit: f64) -> impl Iterator<Item = f64> {
    let scaled = (0..9).map(move |places| number / 10_f64.powi(places));
    scaled.filter(move |degrees| degrees.abs() <= limit).take(SCALES)
}

/// To seven decimals, a centimetre.
fn rounded(degrees: f64) -> f64 {
    (degrees * 1e7).round() / 1e7
}

#[cfg(test)]
mod tests {
    use super::super::market::tests::market;
    use super::*;

    fn read(latitude: f64, longitude: f64) -> Vec<(f64, f64)> {
        readings(latitude, longitude).into_iter().map(Point::degrees).collect()
    }

    #[test]
    fn the_right_way_to_read_two_numbers_is_among_the_first_four() {
        for (numbers, position) in [
            ((37942333.0, 27434544.0), (37.942333, 27.434544)),
            ((3660125.0, 2743454.0), (36.60125, 27.43454)),
            ((37942333.0, 2743454.0), (37.942333, 27.43454)),
            ((41.054813, 28.997175), (41.054813, 28.997175)),
        ] {
            assert!(read(numbers.0, numbers.1).contains(&position), "{numbers:?}");
        }
    }

    #[test]
    fn zeros_are_no_position() {
        assert_eq!(read(0.0, 0.0), []);
        assert_eq!(read(0.2, 0.3), []);
        assert_eq!(read(0.2, 9.4)[0], (0.2, 9.4));
        assert_eq!(read(0.0, 9.4), [(0.0, 9.4), (0.0, 0.94)]);
    }

    #[test]
    fn our_hotels_decide_how_the_numbers_are_read() {
        let market = market();
        let anchored = |name: &str, lat_raw, lon_raw| {
            let hotel = Listed {
                name: name.to_owned(),
                lat_raw,
                lon_raw,
                ..Listed::default()
            };
            let (position, anchor) = position(&hotel, &market);
            (position.map(Point::degrees), anchor)
        };
        let found = (Some((37.942333, 27.434544)), Anchor::CatalogResolved);
        assert_eq!(anchored("Güllü Konakları", 37942333.0, 27434544.0), found);
        let found = (Some((41.054813, 28.997175)), Anchor::CatalogResolved);
        assert_eq!(anchored("Semsan Hotel", 41.054813, 28.997175), found);
        assert_eq!(anchored("x", 0.9, 0.0), (Some((0.9, 0.0)), Anchor::SingleReading));
        assert_eq!(anchored("x", 0.0, 0.0), (None, Anchor::Nowhere));
        let far = (Some((-33.865143, 151.2099)), Anchor::Uncorroborated);
        assert_eq!(anchored("Nowhere Inn", -33865143.0, 151209900.0), far);
    }
}
