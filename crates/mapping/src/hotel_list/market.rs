//! Our hotels in the countries of a supplier, ready to be looked through.
//!
//! They are at once the hotels to choose from, the map that puts the list in its place, and the names that say which words
//! are rare. That is why only some countries are read: held against the names of the whole world, Turkish words are rare.

use std::collections::HashMap;

use abeds_db::market::{self, MarketHotel};
use abeds_db::{Error, Result};
use abeds_matching::geo::Point;
use abeds_matching::{Candidate, Catalogue, Name, Phone, Score, Scorer, Vocabulary, normalize_name};

use super::grid::Grid;

/// A number that more hotels have than this belongs to a chain or an agent, and says nothing about any of them. It counts
/// hotels and not properties, so three suppliers that sell one hotel do not spoil its number.
const HOTELS_WITH_A_NUMBER: usize = 2;

pub(super) struct Market {
    pub hotels: Vec<MarketHotel>,
    names: Vec<Name>,
    /// Normalised.
    cities: Vec<String>,
    /// Only the hotels with a name. Of one without nobody could tell from a list whether it is the one.
    grid: Grid,
    by_member: HashMap<String, usize>,
    vocabulary: Vocabulary,
    /// Only the numbers that say nothing are known here.
    catalogue: Catalogue,
}

impl Market {
    pub async fn read(countries: &[String]) -> Result<Self> {
        let hotels = market::hotels(countries).await?;
        if hotels.is_empty() {
            return Err(Error::msg(format!("we have no hotels in {}", countries.join(", "))));
        }
        Ok(Self::new(hotels, &market::place_names(countries).await?))
    }

    /// `places` are the names of towns and regions. Those of the hotels' own cities come on top.
    fn new(hotels: Vec<MarketHotel>, places: &[String]) -> Self {
        let mut vocabulary = Vocabulary::default();
        places.iter().for_each(|place| vocabulary.add("", place));
        let mut by_member = HashMap::new();
        let mut numbers: HashMap<String, usize> = HashMap::new();
        for (hotel, at) in hotels.iter().zip(0..) {
            vocabulary.add(&hotel.name, &hotel.city);
            by_member.extend(hotel.members.iter().map(|member| (member.clone(), at)));
            if let Some(number) = Phone::new(&hotel.phone).key() {
                *numbers.entry(number.to_owned()).or_default() += 1;
            }
        }
        numbers.retain(|_, hotels| *hotels > HOTELS_WITH_A_NUMBER);
        let names = Vec::from_iter(hotels.iter().map(|hotel| Name::new(&hotel.name)));
        let on_the_map = hotels
            .iter()
            .zip(&names)
            .map(|(hotel, name)| position(hotel).filter(|_| !name.is_empty()));
        Self {
            cities: hotels.iter().map(|hotel| normalize_name(&hotel.city)).collect(),
            grid: Grid::new(on_the_map),
            names,
            by_member,
            vocabulary,
            catalogue: Catalogue {
                shared_phones: numbers.into_keys().collect(),
                ..Catalogue::default()
            },
            hotels,
        }
    }

    /// The hotels within so many metres by their number, with their distance, in no order.
    pub fn near(&self, here: Point, metres: f64) -> impl Iterator<Item = (usize, f64)> {
        self.grid.near(here, metres)
    }

    /// The hotels in a city, or all of them when it has no name.
    pub fn in_city(&self, city: &str) -> impl Iterator<Item = usize> {
        let city = normalize_name(city);
        let cities = self.cities.iter().zip(0..);
        cities.filter_map(move |(other, at)| (city.is_empty() || *other == city).then_some(at))
    }

    /// The hotel that a supplier sells under this code. An empty code is none.
    pub fn member(&self, supplier: &str, code: &str) -> Option<&MarketHotel> {
        let at = self.by_member.get(&format!("{supplier}:{code}"));
        at.filter(|_| !code.is_empty()).map(|at| &self.hotels[*at])
    }

    /// How alike a name is to that of a hotel, by the characters.
    pub fn similarity(&self, name: &Name, at: usize) -> f64 {
        name.similarity(&self.names[at])
    }

    /// How well a name agrees with that of a hotel, by the words and how rare they are here.
    pub fn agreement(&self, name: &Name, at: usize) -> f64 {
        self.agreement_of(name, &self.names[at])
    }

    pub fn agreement_of(&self, a: &Name, b: &Name) -> f64 {
        self.vocabulary.agreement(a, b)
    }

    /// Whether one of these numbers is that of a hotel. A number that several hotels share is nobody's.
    pub fn has_number(&self, hotel: &MarketHotel, numbers: &[String]) -> bool {
        let own = Phone::new(&hotel.phone);
        let is_shared = || own.key().is_some_and(|key| self.catalogue.shared_phones.contains(key));
        own.is_plausible() && !is_shared() && numbers.iter().any(|number| own.matches(&Phone::new(number)))
    }

    /// How likely `source` is each of these hotels, given the others.
    pub fn score(&self, source: &Candidate, hotels: &[usize]) -> Vec<Score> {
        let scorer = Scorer {
            vocabulary: Some(&self.vocabulary),
            catalogue: Some(&self.catalogue),
            ..Scorer::default()
        };
        let hotels = Vec::from_iter(hotels.iter().map(|at| candidate(&self.hotels[*at])));
        scorer.score_all(source, &Vec::from_iter(&hotels))
    }
}

/// `None` when nobody knows where a hotel is.
pub(super) fn position(hotel: &MarketHotel) -> Option<Point> {
    Point::new(hotel.latitude, hotel.longitude)
}

fn candidate(hotel: &MarketHotel) -> Candidate {
    Candidate {
        hotel_id: hotel.hotel_id.clone(),
        supplier: "catalogue".to_owned(),
        name: hotel.name.clone(),
        city: hotel.city.clone(),
        country_code: hotel.country_code.clone(),
        postal_code: hotel.postal_code.clone(),
        address: hotel.address.clone(),
        position: position(hotel),
        star_rating: hotel.star_rating,
        phone: hotel.phone.clone(),
        ..Candidate::default()
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    fn hotel(id: &str, name: &str, city: &str, latitude: f64, longitude: f64, members: &[&str]) -> MarketHotel {
        MarketHotel {
            hotel_id: id.to_owned(),
            name: name.to_owned(),
            city: city.to_owned(),
            country_code: "TR".to_owned(),
            latitude,
            longitude,
            members: members.iter().map(|member| member.to_string()).collect(),
            ..MarketHotel::default()
        }
    }

    /// A few hotels of the Aegean: two of one chain side by side, one that we have twice, and enough others for "hotel" to
    /// be a common word.
    pub fn market() -> Market {
        let mut hotels = vec![
            MarketHotel {
                address: "Şirince Köyü No: 44".to_owned(),
                phone: "+90 232 898 31 31".to_owned(),
                ..hotel(
                    "H1",
                    "Güllü Konakları",
                    "Selçuk",
                    37.942384,
                    27.433741,
                    &["expedia:10962533"],
                )
            },
            hotel(
                "H2",
                "Crystal Waterworld Resort",
                "Belek",
                36.86,
                31.05,
                &["expedia:111"],
            ),
            hotel(
                "H3",
                "Crystal Paraiso Verde Resort",
                "Belek",
                36.861,
                31.052,
                &["expedia:222", "juniper:JP222"],
            ),
            hotel(
                "H4",
                "Villa Daffodil - Special Class",
                "Fethiye",
                36.6,
                29.1,
                &["expedia:4127764"],
            ),
            hotel(
                "H5",
                "Villa Daffodil Hotel",
                "Fethiye",
                36.6003,
                29.1002,
                &["juniper:JP990353"],
            ),
            hotel(
                "H6",
                "Semsan Hotel",
                "Istanbul",
                41.054813,
                28.997175,
                &["expedia:7725333"],
            ),
        ];
        hotels.extend((0..40).map(|at| {
            let north = 36.9 + f64::from(at) * 0.01;
            MarketHotel {
                phone: "+90 242 555 10 20".to_owned(),
                ..hotel(
                    &format!("HF{at}"),
                    &format!("Filler{at} Hotel"),
                    "Antalya",
                    north,
                    30.7,
                    &[],
                )
            }
        }));
        let places = ["Selçuk", "Belek", "Fethiye", "İstanbul", "Antalya"].map(str::to_owned);
        Market::new(hotels, &places)
    }

    #[test]
    fn a_number_that_many_hotels_share_is_nobodys() {
        let market = market();
        let number = |number: &str| vec!["n/a".to_owned(), number.to_owned()];
        assert!(market.has_number(&market.hotels[0], &number("0232 898 3131")));
        assert!(!market.has_number(&market.hotels[0], &number("0232 898 3132")));
        assert!(!market.has_number(&market.hotels[6], &number("0242 555 10 20")));
    }

    #[test]
    fn a_hotel_is_found_by_the_code_of_a_supplier() {
        let market = market();
        assert_eq!(market.member("juniper", "JP222").unwrap().hotel_id, "H3");
        assert!(market.member("expedia", "JP222").is_none());
        assert_eq!(market.in_city("ISTANBUL").count(), 1);
        assert_eq!(market.in_city("").count(), market.hotels.len());
    }
}
