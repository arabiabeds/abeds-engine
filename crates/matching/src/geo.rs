//! The position of a property, and how far two of them are apart.

use crate::math::{atan2, cos, sin};

/// The radius Go measures with.
const EARTH_RADIUS_M: f64 = 6_371_000.0;
/// π / 180, rounded once. Multiplying by π and dividing by 180 rounds twice and ends in other bits.
const RADIANS: f64 = 0.017453292519943295;

/// A position a supplier stated.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    latitude: f64,
    longitude: f64,
}

impl Point {
    /// `None` for (0, 0), which suppliers write for "no position". A zero on one axis only is a
    /// real place, on the equator or the prime meridian.
    pub fn new(latitude: f64, longitude: f64) -> Option<Self> {
        (latitude != 0.0 || longitude != 0.0).then_some(Self { latitude, longitude })
    }

    /// The latitude and the longitude.
    pub fn degrees(self) -> (f64, f64) {
        (self.latitude, self.longitude)
    }

    /// Great-circle distance in metres, by the haversine formula. The operations are Go's, one by
    /// one: another order gives other last bits.
    pub fn distance_m(self, other: Self) -> f64 {
        let half_latitude = sin((other.latitude - self.latitude) * RADIANS / 2.0);
        let half_longitude = sin((other.longitude - self.longitude) * RADIANS / 2.0);
        let latitudes = cos(self.latitude * RADIANS) * cos(other.latitude * RADIANS);
        let h = half_latitude * half_latitude + latitudes * half_longitude * half_longitude;
        // Rounding can carry `h` past 1 for opposite points of the earth. Go then answers NaN, which
        // passes its "within 100 m" tests.
        EARTH_RADIUS_M * (2.0 * atan2(h.sqrt(), (1.0 - h).max(0.0).sqrt()))
    }

    /// The key placeholder positions are looked up by. Whoever collects them has to round the same
    /// way, or none is ever found.
    pub fn key(self) -> CoordKey {
        let round = |degrees: f64| (degrees * 1e5).round() as i64;
        CoordKey {
            latitude: round(self.latitude),
            longitude: round(self.longitude),
        }
    }
}

/// A position rounded to five decimals, about a metre, in units of 0.00001 degrees.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CoordKey {
    pub latitude: i64,
    pub longitude: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_island_is_no_position() {
        assert_eq!(Point::new(0.0, 0.0), None);
        assert!(Point::new(0.0, 6.6).is_some());
    }

    #[test]
    fn a_degree_of_latitude_is_111_km() {
        let [a, b] = [41.0, 42.0].map(|latitude| Point::new(latitude, 29.0).unwrap());
        assert_eq!(a.distance_m(b).round(), 111_195.0);
        assert_eq!(a.distance_m(a), 0.0);
    }

    #[test]
    fn opposite_points_are_half_the_earth_apart() {
        let [a, b] = [(7.948, 50.13137), (-7.948, -129.86863)].map(|(lat, lng)| Point::new(lat, lng).unwrap());
        assert_eq!(a.distance_m(b).round(), 20_015_087.0);
    }
}
