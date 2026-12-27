//! How far a hotel is from the point a search is made around.

use crate::money::round1;
use crate::request::Around;

/// The mean radius of the earth.
const EARTH_RADIUS_KM: f64 = 6371.0088;

/// The distance on the globe to one decimal, 100 metres. Distances are compared after this rounding,
/// so hotels of the same 100 metres are ordered by their id.
pub(crate) fn kilometres(from: Around, latitude: f64, longitude: f64) -> f64 {
    round1(exact_kilometres((from.latitude, from.longitude), (latitude, longitude)))
}

/// The distance between two points, each as latitude and longitude, to the metre.
pub fn metres(from: (f64, f64), to: (f64, f64)) -> i64 {
    (exact_kilometres(from, to) * 1000.0).round() as i64
}

fn exact_kilometres(from: (f64, f64), (latitude, longitude): (f64, f64)) -> f64 {
    let (from_latitude, to_latitude) = (from.0.to_radians(), latitude.to_radians());
    let half_latitude = (latitude - from.0).to_radians() / 2.0;
    let half_longitude = (longitude - from.1).to_radians() / 2.0;
    let chord = half_latitude.sin().powi(2) + from_latitude.cos() * to_latitude.cos() * half_longitude.sin().powi(2);
    // Rounding can lift the value of two opposite points just above 1, where `asin` has no answer.
    2.0 * EARTH_RADIUS_KM * chord.min(1.0).sqrt().asin()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_along_the_globe() {
        let dubai = Around {
            latitude: 25.2048,
            longitude: 55.2708,
            radius_km: 10.0,
        };
        assert_eq!(kilometres(dubai, 25.2048, 55.2708), 0.0);
        assert_eq!(kilometres(dubai, 24.4539, 54.3773), 122.9);
        assert_eq!(metres((25.2048, 55.2708), (24.4539, 54.3773)), 122_890);
        // The other side of the earth.
        assert_eq!(kilometres(dubai, -25.2048, -124.7292), 20015.1);
    }
}
