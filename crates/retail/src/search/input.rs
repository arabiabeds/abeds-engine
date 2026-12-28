//! What an agent searches for: the form as the pages send it, and the search it stands for.

use abeds_db::Result;
use abeds_search::offer::{Board, Refundability};
use abeds_search::request::{Draft, DraftBox, DraftFilters, DraftGeo, DraftRoom, MAX_ROOMS};
use serde::{Deserialize, Serialize};

use crate::input::{currency, invalid, nationality};

const MAX_ADULTS: i64 = 8;
const MAX_CHILDREN: usize = 6;
/// Whoever is 18 is an adult.
const MAX_CHILD_AGE: i64 = 17;

/// How far around a hotel its neighbours are looked for. The page can only narrow it.
const NEARBY_KM: f64 = 5.0;

/// The most hotels an agent gets.
const MAX_HOTELS: i64 = 200;

/// `POST /searches`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct SearchInput {
    pub destination: String,
    pub region_id: String,
    pub property_id: String,
    /// The part of the map the agent looks at. It takes the place of whatever else is named; a hotel beside it is
    /// still the one the distances are measured from.
    pub bbox: Option<MapBox>,
    /// Asks for the hotels around `property_id` and not for that hotel alone, which is what a hotel page wants.
    pub nearby: bool,
    pub checkin: String,
    pub checkout: String,
    /// One entry for each room. `adults` and `rooms` are the older way to say it, for rooms that are all the same.
    pub occupancies: Vec<Occupancy>,
    pub adults: i64,
    pub rooms: i64,
    /// Empty for the agency's own.
    pub currency: String,
    /// The guests', or empty when nobody asked them.
    pub nationality: String,
    /// What the agent adds for this customer.
    pub markup_percent: f64,
    pub board_types: Vec<String>,
    pub refundability: Vec<String>,
    pub star_min: f64,
    pub sort: String,
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(default)]
pub struct MapBox {
    pub south: f64,
    pub west: f64,
    pub north: f64,
    pub east: f64,
}

/// One room of the party.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Occupancy {
    pub adults: i64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children_ages: Vec<i64>,
}

/// The order of the hotels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Order {
    #[default]
    Price,
    PriceDesc,
    Stars,
    Name,
    /// From the hotel that was searched for, which comes first itself. By price when none was.
    Distance,
}

impl Order {
    fn parse(text: &str) -> Option<Self> {
        match text {
            "price" => Some(Self::Price),
            "price_desc" => Some(Self::PriceDesc),
            "stars" => Some(Self::Stars),
            "name" => Some(Self::Name),
            "distance" => Some(Self::Distance),
            _ => None,
        }
    }
}

/// What only the retail site does with the hotels a search finds. The search itself knows nothing of it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Wishes {
    pub markup_percent: f64,
    /// Empty for all, like the next one. Both are looked at after the agency's own terms are known.
    pub boards: Vec<Board>,
    pub refundability: Vec<Refundability>,
    pub order: Order,
}

impl SearchInput {
    /// Checks everything the retail site has rules of its own for, and fills in what is missing.
    pub(super) fn check(&mut self, agency_currency: &str) -> Result<Wishes> {
        for text in [&mut self.destination, &mut self.region_id, &mut self.property_id] {
            *text = text.trim().to_owned();
        }
        if !self.names_a_place() && self.bbox.is_none() {
            return Err(invalid("destination", "choose a destination or a hotel"));
        }
        self.check_party()?;
        if self.currency.trim().is_empty() {
            agency_currency.clone_into(&mut self.currency);
        }
        self.currency = currency("currency", &self.currency)?;
        self.nationality = nationality(&self.nationality)?;
        if self.markup_percent < 0.0 || self.markup_percent > 100.0 {
            return Err(invalid("markup_percent", "markup_percent must be between 0 and 100"));
        }
        let boards = known(&self.board_types, &Board::ALL, Board::as_str);
        let boards = boards.ok_or_else(|| invalid("board_types", "board_types must be among RO, BB, HB, FB, AI"))?;
        let refundability = known(&self.refundability, &REFUNDABILITY, Refundability::as_str);
        let refundability = refundability.ok_or_else(|| {
            let message = "refundability must be among refundable, non_refundable, partially_refundable";
            invalid("refundability", message)
        })?;
        if self.star_min < 0.0 || self.star_min > 5.0 {
            return Err(invalid("star_min", "star_min must be between 0 and 5"));
        }
        let order = match &*self.sort {
            "" if self.is_around_a_hotel() => Order::Distance,
            "" => Order::Price,
            sort => Order::parse(sort)
                .ok_or_else(|| invalid("sort", "sort must be one of price, price_desc, stars, name, distance"))?,
        };
        Ok(Wishes {
            markup_percent: self.markup_percent,
            boards,
            refundability,
            order,
        })
    }

    pub(super) fn names_a_place(&self) -> bool {
        !(self.destination.is_empty() && self.region_id.is_empty() && self.property_id.is_empty())
    }

    pub(super) fn is_around_a_hotel(&self) -> bool {
        self.nearby && !self.property_id.is_empty()
    }

    /// The agent opened a hotel's own page.
    pub(super) fn is_for_one_hotel(&self) -> bool {
        !self.property_id.is_empty() && !self.nearby && self.bbox.is_none()
    }

    pub(crate) fn check_party(&mut self) -> Result<()> {
        if self.occupancies.is_empty() {
            let adults = if self.adults == 0 { 2 } else { self.adults };
            let rooms = if self.rooms == 0 { 1 } else { self.rooms };
            check_adults("adults", adults)?;
            if !(1..=MAX_ROOMS as i64).contains(&rooms) {
                return Err(invalid("rooms", format!("rooms must be between 1 and {MAX_ROOMS}")));
            }
            let room = Occupancy {
                adults,
                children_ages: Vec::new(),
            };
            self.occupancies = vec![room; rooms as usize];
            return Ok(());
        }
        if self.occupancies.len() > MAX_ROOMS {
            return Err(invalid("occupancies", format!("at most {MAX_ROOMS} rooms")));
        }
        for (at, room) in self.occupancies.iter().enumerate() {
            check_adults(&format!("occupancies[{at}].adults"), room.adults)?;
            let field = format!("occupancies[{at}].children_ages");
            if room.children_ages.len() > MAX_CHILDREN {
                return Err(invalid(&field, format!("at most {MAX_CHILDREN} children per room")));
            }
            if room.children_ages.iter().any(|age| !(0..=MAX_CHILD_AGE).contains(age)) {
                return Err(invalid(
                    &field,
                    format!("each age must be between 0 and {MAX_CHILD_AGE}"),
                ));
            }
        }
        Ok(())
    }

    /// The search for all agencies' suppliers. `center` is where the named hotel is, when its neighbours are wanted and
    /// somebody knows its place; without a place the hotel is searched alone.
    pub(super) fn draft(&self, center: Option<(f64, f64)>) -> Draft {
        let mut draft = Draft {
            checkin: self.checkin.clone(),
            checkout: self.checkout.clone(),
            occupancies: self
                .occupancies
                .iter()
                .map(|room| DraftRoom {
                    adults: room.adults,
                    children_ages: room.children_ages.clone(),
                })
                .collect(),
            currency: self.currency.clone(),
            nationality: self.nationality.clone(),
            filters: DraftFilters {
                star_min: Some(self.star_min).filter(|star| *star > 0.0),
                ..Default::default()
            },
            sort: "price_asc".to_owned(),
            limit: MAX_HOTELS,
            ..Default::default()
        };
        if let Some(MapBox {
            south,
            west,
            north,
            east,
        }) = self.bbox
        {
            draft.bbox = Some(DraftBox {
                south: Some(south),
                west: Some(west),
                north: Some(north),
                east: Some(east),
            });
            return draft;
        }
        draft.destination.clone_from(&self.destination);
        draft.region_id.clone_from(&self.region_id);
        match center {
            Some((latitude, longitude)) => {
                draft.geo = Some(DraftGeo {
                    latitude: Some(latitude),
                    longitude: Some(longitude),
                    radius_km: Some(NEARBY_KM),
                });
                draft.sort = "distance_asc".to_owned();
            }
            None if !self.property_id.is_empty() => draft.property_ids = vec![self.property_id.clone()],
            None => {}
        }
        draft
    }
}

const REFUNDABILITY: [Refundability; 3] = [
    Refundability::Refundable,
    Refundability::NonRefundable,
    Refundability::PartiallyRefundable,
];

/// `None` when one of the words is unknown.
fn known<T: Copy>(words: &[String], values: &[T], name: fn(T) -> &'static str) -> Option<Vec<T>> {
    let find = |word: &String| values.iter().copied().find(|value| name(*value) == word);
    words.iter().map(find).collect()
}

fn check_adults(field: &str, adults: i64) -> Result<()> {
    if (1..=MAX_ADULTS).contains(&adults) {
        return Ok(());
    }
    let message = format!("adults must be between 1 and {MAX_ADULTS} per room");
    Err(invalid(field, message))
}
