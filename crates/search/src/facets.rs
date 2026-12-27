//! Facets: how many hotels of a search carry each value, for building filters.

use hashbrown::HashMap;
use serde::Serialize;

use crate::answer::Hotel;
use crate::money::round2;
use crate::offer::Board;

/// How many hotels carry each value, most common first, then alphabetical. A hotel counts once per
/// value, however many of its rooms and rates have it.
#[derive(Debug, Serialize)]
pub struct Facets {
    /// By display name, not by key.
    pub amenities: Vec<Count>,
    pub themes: Vec<Count>,
    pub tags: Vec<Count>,
    pub categories: Vec<Count>,
    pub room_tags: Vec<Count>,
    pub board_types: Vec<Count>,
    pub refundability: Vec<Count>,
    /// For how many hotels each supplier brought an offer, by code; for operators only. A filter by
    /// supplier does not change it, so that the other suppliers stay on offer.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub suppliers: Vec<Count>,
    pub price: Range,
    /// Over rated hotels only: 0 is an unknown star.
    pub star: Range,
}

#[derive(Debug, Serialize)]
pub struct Count {
    pub value: String,
    pub count: usize,
}

/// Both ends are 0 when there was nothing to measure.
#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Range {
    pub min: f64,
    pub max: f64,
}

/// Counts facets one hotel at a time, so the hotels need not be kept.
#[derive(Default)]
pub(crate) struct FacetCounter<'a> {
    /// The number of the current hotel, from 1: `Counts` takes 0 for "never counted".
    hotels: usize,
    amenities: Counts<'a>,
    themes: Counts<'a>,
    tags: Counts<'a>,
    categories: Counts<'a>,
    room_tags: Counts<'a>,
    board_types: Counts<'a>,
    refundability: Counts<'a>,
    /// `None` until the first hotel, so that an empty range is not taken for a price of 0.
    price: Option<Range>,
    star: Option<Range>,
}

impl<'a> FacetCounter<'a> {
    pub(crate) fn add(&mut self, hotel: &Hotel<'a>) {
        self.hotels += 1;
        let n = self.hotels;
        let rates = || hotel.rooms.iter().flat_map(|room| &room.rates);
        self.amenities
            .add(n, hotel.amenities.iter().map(|amenity| amenity.name));
        self.themes.add(n, hotel.themes.iter().copied());
        self.tags.add(n, hotel.property_tags.iter().copied());
        self.categories.add(n, [hotel.category_name]);
        self.room_tags.add(n, hotel.room_tags.iter().copied());
        let boards = rates().filter_map(|rate| rate.board_type.map(Board::as_str));
        self.board_types.add(n, boards);
        let refundability = rates().map(|rate| rate.refundability.as_str());
        self.refundability.add(n, refundability);
        widen(&mut self.price, hotel.min_rate_per_night);
        if hotel.star_rating > 0.0 {
            widen(&mut self.star, hotel.star_rating);
        }
    }

    pub(crate) fn finish(self) -> Facets {
        let price = self.price.unwrap_or_default();
        Facets {
            amenities: self.amenities.sorted(),
            themes: self.themes.sorted(),
            tags: self.tags.sorted(),
            categories: self.categories.sorted(),
            room_tags: self.room_tags.sorted(),
            board_types: self.board_types.sorted(),
            refundability: self.refundability.sorted(),
            suppliers: Vec::new(),
            price: Range {
                min: round2(price.min),
                max: round2(price.max),
            },
            star: self.star.unwrap_or_default(),
        }
    }
}

/// Per value: how many hotels carry it, and the last hotel counted. Remembering the last hotel is
/// enough to count it once and needs no set of seen values per hotel.
#[derive(Default)]
struct Counts<'a>(HashMap<&'a str, (usize, usize)>);

impl<'a> Counts<'a> {
    /// Counts each value once for the `hotel`-th hotel. An empty value is a missing one.
    fn add(&mut self, hotel: usize, values: impl IntoIterator<Item = &'a str>) {
        for value in values.into_iter().filter(|value| !value.is_empty()) {
            let (count, last) = self.0.entry(value).or_default();
            if *last != hotel {
                (*count, *last) = (*count + 1, hotel);
            }
        }
    }

    fn sorted(self) -> Vec<Count> {
        let counts = self.0.into_iter().map(|(value, (count, _))| Count {
            value: value.into(),
            count,
        });
        let mut counts: Vec<_> = counts.collect();
        counts.sort_unstable_by(|a, b| b.count.cmp(&a.count).then_with(|| a.value.cmp(&b.value)));
        counts
    }
}

fn widen(range: &mut Option<Range>, value: f64) {
    let range = range.get_or_insert(Range { min: value, max: value });
    range.min = range.min.min(value);
    range.max = range.max.max(value);
}
