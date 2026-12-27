//! Finds what lies around a place without looking at everything.

use std::collections::HashMap;

use abeds_matching::geo::Point;

/// The edge of a cell in degrees, about 11 km from north to south.
const CELL: f64 = 0.1;
/// A degree of latitude is a little more than this.
const METRES_PER_DEGREE: f64 = 111_000.0;

/// Things by their number, in cells of a tenth of a degree.
pub(super) struct Grid(HashMap<(i32, i32), Vec<(usize, Point)>>);

impl Grid {
    /// Numbers the things from 0. One without a position keeps its number, and is never found.
    pub fn new(positions: impl Iterator<Item = Option<Point>>) -> Self {
        let mut cells: HashMap<_, Vec<_>> = HashMap::new();
        for (at, position) in positions.enumerate() {
            if let Some(position) = position {
                cells.entry(cell(position)).or_default().push((at, position));
            }
        }
        Self(cells)
    }

    /// Everything within so many metres, with its distance, in no order.
    pub fn near(&self, here: Point, metres: f64) -> impl Iterator<Item = (usize, f64)> {
        let (row, column) = cell(here);
        let reach = |metres_per_degree: f64| (metres / metres_per_degree / CELL).ceil() as i32;
        let rows = reach(METRES_PER_DEGREE);
        // The cells get narrower towards the poles. A place close to one must not ask for the whole circle.
        let narrowed = here.degrees().0.to_radians().cos().max(0.15);
        let columns = reach(METRES_PER_DEGREE * narrowed);
        (row - rows..=row + rows)
            .flat_map(move |row| (column - columns..=column + columns).map(move |column| (row, column)))
            .filter_map(|cell| self.0.get(&cell))
            .flatten()
            .map(move |(at, there)| (*at, here.distance_m(*there)))
            .filter(move |(_, distance)| *distance <= metres)
    }
}

fn cell(position: Point) -> (i32, i32) {
    let (latitude, longitude) = position.degrees();
    ((latitude / CELL).floor() as i32, (longitude / CELL).floor() as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_near_is_found_across_the_edges_of_the_cells() {
        let at = |latitude, longitude| Point::new(latitude, longitude);
        let grid = Grid::new(
            [
                at(41.0001, 29.0),
                at(40.9999, 28.9999),
                None,
                at(41.05, 29.0),
                at(-41.0, 29.0),
            ]
            .into_iter(),
        );
        let found = |metres| {
            let mut found = Vec::from_iter(grid.near(at(41.0, 29.0).unwrap(), metres).map(|(at, _)| at));
            found.sort_unstable();
            found
        };
        assert_eq!(found(100.0), [0, 1]);
        assert_eq!(found(6_000.0), [0, 1, 3]);
    }
}
