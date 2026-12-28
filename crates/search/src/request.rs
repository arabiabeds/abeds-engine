//! What a caller searches for.
//!
//! ```text
//! JSON body, query string, gRPC message -> Draft -> Draft::check -> Request
//! ```
//!
//! A [`Draft`] is what the caller sent. A [`Request`] has every default filled in and every rule
//! checked, so nothing behind it asks again whether a value makes sense. All entrances share
//! [`Draft::check`], which is why the same mistake gets the same answer everywhere.
//!
//! The refusals are word for word the Go service's, except for a body with a value of the wrong
//! type: Go names its own types there.

use abeds_foundation::decode::decode;
use abeds_foundation::error::{ApiError, Code};
use abeds_supplier::{Board, Refundability, RoomOccupancy};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan as _};
use serde::Deserialize;

use crate::Text;

/// A search without dates is for three nights, starting in two weeks.
pub const DEFAULT_CHECKIN_DAYS: i64 = 14;
const DEFAULT_NIGHTS: i64 = 3;
/// The longest stay, in a search and in a quote.
pub const MAX_NIGHTS: i64 = 30;

const DEFAULT_LIMIT: i64 = 100;
const MAX_LIMIT: i64 = 250;
/// The same as for every other list of the API.
pub const MAX_OFFSET: i64 = 10_000;

/// The most rooms of one search, and so the most rates of one quote.
pub const MAX_ROOMS: usize = 8;
/// A limit of the request. How many people a room takes is a property of the room, and a booking
/// checks that.
const MAX_ADULTS: i64 = 20;
const MAX_CHILDREN: usize = 6;
/// Whoever is 18 is an adult.
const MAX_CHILD_AGE: i64 = 17;

/// A map viewport is a metropolitan area. A box the size of a continent would rank every hotel in it.
const MAX_BOX_DEGREES: f64 = 5.0;

/// A search whose values are complete and allowed.
#[derive(Clone, Debug)]
pub struct Request {
    pub checkin: Date,
    pub checkout: Date,
    pub nights: u32,
    /// The requested rooms, one to eight. An offer names them by their place in this list.
    pub party: Vec<RoomOccupancy>,
    /// Trimmed and in upper case. Empty leaves every price in its supplier's currency.
    pub currency: Text,
    /// The guest's nationality, ISO 3166-1 alpha-2; empty when it was not said.
    pub nationality: String,
    /// The hotels, or supplier properties, that are asked for by id.
    pub property_ids: Vec<String>,
    /// The point to search around. Distances are measured from it even when another part of the
    /// request decides where to look.
    pub around: Option<Around>,
    pub viewport: Option<Viewport>,
    pub region_id: String,
    /// A place or a hotel by name.
    pub destination: String,
    pub filters: Filters,
    pub sort: Sort,
    pub limit: usize,
    pub offset: usize,
    /// One rate per room, and no supplier named anywhere in the answer.
    pub best_rate_only: bool,
}

/// Where to look for hotels.
#[derive(Clone, Copy, Debug)]
pub enum Place<'a> {
    Properties(&'a [String]),
    Around(Around),
    Viewport(Viewport),
    Region(&'a str),
    Text(&'a str),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Around {
    pub latitude: f64,
    pub longitude: f64,
    pub radius_km: f64,
}

/// A map viewport. It does not cross the antimeridian.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub south: f64,
    pub west: f64,
    pub north: f64,
    pub east: f64,
}

/// What a hotel or a rate must have to stay in the answer. An empty value filters nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filters {
    pub price_min: Option<f64>,
    pub price_max: Option<f64>,
    pub star_min: Option<f64>,
    pub star_max: Option<f64>,
    pub category: Vec<String>,
    pub amenities: Vec<String>,
    pub themes: Vec<String>,
    pub tags: Vec<String>,
    pub room_tags: Vec<String>,
    pub refundable_only: bool,
    pub breakfast_included: bool,
    /// Any of these.
    pub board_types: Vec<Board>,
    /// Any of these.
    pub refundability: Vec<Refundability>,
    /// In lower case. Only the offers of these suppliers are priced at all, so a hotel is priced and
    /// described by them alone. Whoever may not see suppliers may not filter by them either: the
    /// entrance empties this list.
    pub suppliers: Vec<String>,
    pub country_code: String,
    pub city: String,
    pub name_contains: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Recommended,
    PriceAsc,
    PriceDesc,
    StarDesc,
    StarAsc,
    NameAsc,
    NameDesc,
    /// Only in a search around a point.
    DistanceAsc,
    /// The same order as `StarDesc`: no supplier sends a rating by guests.
    RatingDesc,
}

impl Sort {
    /// In the order in which a refusal lists them.
    pub const ALL: [Self; 9] = [
        Self::Recommended,
        Self::PriceAsc,
        Self::PriceDesc,
        Self::StarDesc,
        Self::StarAsc,
        Self::NameAsc,
        Self::NameDesc,
        Self::DistanceAsc,
        Self::RatingDesc,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Recommended => "recommended",
            Self::PriceAsc => "price_asc",
            Self::PriceDesc => "price_desc",
            Self::StarDesc => "star_desc",
            Self::StarAsc => "star_asc",
            Self::NameAsc => "name_asc",
            Self::NameDesc => "name_desc",
            Self::DistanceAsc => "distance_asc",
            Self::RatingDesc => "rating_desc",
        }
    }
}

impl Request {
    /// The one part of the request that decides where to look. The more exact one wins: ids, then a
    /// point, a viewport, a region and at last a name.
    pub fn place(&self) -> Place<'_> {
        if !self.property_ids.is_empty() {
            Place::Properties(&self.property_ids)
        } else if let Some(around) = self.around {
            Place::Around(around)
        } else if let Some(viewport) = self.viewport {
            Place::Viewport(viewport)
        } else if !self.region_id.is_empty() {
            Place::Region(&self.region_id)
        } else {
            Place::Text(&self.destination)
        }
    }
}

/// A search as a caller sent it. The names are those of the JSON body.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Draft {
    pub checkin: String,
    pub checkout: String,
    /// The adults in every room, for callers that do not send `occupancies`.
    pub occupancy: i64,
    /// The children in every room, like `occupancy`.
    pub children_ages: Vec<i64>,
    pub rooms: i64,
    pub occupancies: Vec<DraftRoom>,
    pub currency: String,
    pub nationality: String,
    pub destination: String,
    pub region_id: String,
    pub property_ids: Vec<String>,
    pub geo: Option<DraftGeo>,
    pub bbox: Option<DraftBox>,
    pub filters: DraftFilters,
    pub sort: String,
    pub limit: i64,
    pub offset: i64,
    pub show_best_rate_only: bool,
    /// Counts only for a platform owner who has chosen no organization. Everybody else searches for
    /// their own, whatever they send. It is not carried into the [`Request`]: the entrance that
    /// knows the caller decides.
    pub organization_id: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct DraftRoom {
    pub adults: i64,
    pub children_ages: Vec<i64>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(default)]
pub struct DraftGeo {
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub radius_km: Option<f64>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(default)]
pub struct DraftBox {
    pub south: Option<f64>,
    pub west: Option<f64>,
    pub north: Option<f64>,
    pub east: Option<f64>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct DraftFilters {
    pub price_min: Option<f64>,
    pub price_max: Option<f64>,
    pub star_min: Option<f64>,
    pub star_max: Option<f64>,
    pub category: Vec<String>,
    pub amenities: Vec<String>,
    pub themes: Vec<String>,
    pub tags: Vec<String>,
    pub room_tags: Vec<String>,
    pub refundable_only: bool,
    pub breakfast_included: bool,
    pub board_types: Vec<String>,
    pub refundability: Vec<String>,
    pub suppliers: Vec<String>,
    pub country_code: String,
    pub city: String,
    pub name_contains: String,
}

type Result<T> = std::result::Result<T, ApiError>;

impl Draft {
    /// Reads a request body.
    pub fn from_json(body: &[u8]) -> Result<Self> {
        if String::from_utf8_lossy(body).trim().is_empty() {
            return Err(ApiError::invalid("request body is empty; send a JSON search request"));
        }
        decode(body)
            .map_err(|unreadable| ApiError::invalid(format!("request body is not valid JSON: {}", unreadable.reason)))
    }

    /// Reads a query string, in which a filter stands beside the other names and a list is separated
    /// by commas. A number or a switch that cannot be read counts as not sent, except where a wrong
    /// guess would price another party.
    pub fn from_query<'q>(value_of: impl Fn(&str) -> Option<&'q str>) -> Result<Self> {
        let text = |name: &str| value_of(name).unwrap_or_default();
        let list = |name: &str| text(name).split(',').map(str::to_owned).collect::<Vec<_>>();
        let number = |name: &str| text(name).trim().parse().unwrap_or(0);
        let decimal = |name: &str| text(name).trim().parse::<f64>().ok();
        let switch = |name: &str| {
            let value = text(name).trim().to_lowercase();
            ["1", "true", "yes", "on"].contains(&value.as_str())
        };

        let (latitude, longitude, radius_km) = (decimal("latitude"), decimal("longitude"), decimal("radius_km"));
        let has_geo = latitude.is_some() || longitude.is_some() || radius_km.is_some();
        Ok(Self {
            checkin: text("checkin").to_owned(),
            checkout: text("checkout").to_owned(),
            occupancy: number("occupancy"),
            // An unreadable age becomes one that is refused.
            children_ages: trimmed(list("children_ages"))
                .iter()
                .map(|age| age.parse().unwrap_or(-1))
                .collect(),
            rooms: number("rooms"),
            occupancies: rooms_of(text("occupancies"))?,
            currency: text("currency").to_owned(),
            nationality: text("nationality").to_owned(),
            destination: text("destination").to_owned(),
            region_id: text("region_id").to_owned(),
            property_ids: list("property_ids"),
            geo: has_geo.then_some(DraftGeo {
                latitude,
                longitude,
                radius_km,
            }),
            bbox: None,
            filters: DraftFilters {
                price_min: decimal("price_min"),
                price_max: decimal("price_max"),
                star_min: decimal("star_min"),
                star_max: decimal("star_max"),
                category: list("category"),
                amenities: list("amenities"),
                themes: list("themes"),
                tags: list("tags"),
                room_tags: list("room_tags"),
                refundable_only: switch("refundable_only"),
                breakfast_included: switch("breakfast_included"),
                board_types: list("board_types"),
                refundability: list("refundability"),
                suppliers: list("suppliers"),
                country_code: text("country_code").to_owned(),
                city: text("city").to_owned(),
                name_contains: text("name_contains").to_owned(),
            },
            sort: text("sort").to_owned(),
            limit: number("limit"),
            offset: number("offset"),
            show_best_rate_only: switch("show_best_rate_only"),
            organization_id: 0,
        })
    }

    /// Fills in the defaults and refuses what is not allowed. `today` is the day in UTC, because a
    /// date of the request has no zone of its own.
    ///
    /// A check-in in the past passes here. That is a business rule with an error of its own, and
    /// quoting and booking share it.
    pub fn check(self, today: Date) -> Result<Request> {
        // An incomplete place is refused before anything else, as in Go.
        let viewport = self.bbox.map(DraftBox::complete).transpose()?;
        let around = self.geo.map(DraftGeo::complete).transpose()?;

        let (checkin, checkout, nights) = stay(&self.checkin, &self.checkout, today)?;
        let party = party(self.occupancy, self.children_ages, self.rooms, self.occupancies)?;
        let currency = self.currency.trim().to_uppercase();
        if !currency.is_empty() && currency.len() != 3 {
            return Err(invalid("currency", "currency must be a 3-letter uppercase code"));
        }
        let nationality = self.nationality.trim().to_uppercase();
        let is_country = nationality.len() == 2 && nationality.bytes().all(|letter| letter.is_ascii_uppercase());
        if !nationality.is_empty() && !is_country {
            return Err(invalid(
                "nationality",
                "nationality must be an ISO 3166-1 alpha-2 country code, e.g. SA",
            ));
        }

        let property_ids = trimmed(self.property_ids);
        let region_id = self.region_id.trim().to_owned();
        let destination = self.destination.trim().to_owned();
        if let Some(around) = around {
            around.check()?;
        }
        if let Some(viewport) = viewport {
            viewport.check()?;
        }
        if property_ids.is_empty()
            && around.is_none()
            && viewport.is_none()
            && region_id.is_empty()
            && destination.is_empty()
        {
            return Err(ApiError::invalid(
                "a destination is required: send one of property_ids, geo{latitude,longitude,radius_km}, \
                 bbox{south,west,north,east}, region_id or destination",
            ));
        }

        let sort = sort(&self.sort)?;
        if sort == Sort::DistanceAsc && around.is_none() {
            return Err(invalid("sort", "distance_asc requires a geo search"));
        }
        // A limit is brought into range. An offset beyond the range is refused: a client that pages
        // by offset and gets page 1 again would never stop.
        if self.offset > MAX_OFFSET {
            return Err(invalid("offset", format!("offset must not exceed {MAX_OFFSET}")));
        }
        let limit = if self.limit <= 0 {
            DEFAULT_LIMIT
        } else {
            self.limit.min(MAX_LIMIT)
        };

        Ok(Request {
            checkin,
            checkout,
            nights,
            party,
            currency: currency.into(),
            nationality,
            property_ids,
            around,
            viewport,
            region_id,
            destination,
            filters: self.filters.check()?,
            sort,
            limit: limit as usize,
            offset: self.offset.max(0) as usize,
            best_rate_only: self.show_best_rate_only,
        })
    }
}

impl DraftGeo {
    /// All three or nothing: a radius that is missing must not become one of 0.
    fn complete(self) -> Result<Around> {
        match (self.latitude, self.longitude, self.radius_km) {
            (Some(latitude), Some(longitude), Some(radius_km)) => Ok(Around {
                latitude,
                longitude,
                radius_km,
            }),
            _ => Err(invalid(
                "geo",
                "geo requires latitude, longitude and radius_km together",
            )),
        }
    }
}

impl DraftBox {
    fn complete(self) -> Result<Viewport> {
        match (self.south, self.west, self.north, self.east) {
            (Some(south), Some(west), Some(north), Some(east)) => Ok(Viewport {
                south,
                west,
                north,
                east,
            }),
            _ => Err(invalid("bbox", "bbox requires south, west, north and east together")),
        }
    }
}

impl Around {
    fn check(self) -> Result<()> {
        // Written so that NaN passes, as it does in Go: a query string can hold one.
        if self.latitude < -90.0 || self.latitude > 90.0 {
            return Err(invalid("geo.latitude", "latitude must be between -90 and 90"));
        }
        if self.longitude < -180.0 || self.longitude > 180.0 {
            return Err(invalid("geo.longitude", "longitude must be between -180 and 180"));
        }
        if self.radius_km < 1.0 || self.radius_km > 200.0 {
            return Err(invalid("geo.radius_km", "radius_km must be between 1 and 200"));
        }
        Ok(())
    }
}

impl Viewport {
    fn check(self) -> Result<()> {
        let Self {
            south,
            west,
            north,
            east,
        } = self;
        let message = if south < -90.0 || north > 90.0 || south >= north {
            "bbox needs -90 <= south < north <= 90"
        } else if west < -180.0 || east > 180.0 || west >= east {
            "bbox needs -180 <= west < east <= 180 (a box does not cross the antimeridian)"
        } else if north - south > MAX_BOX_DEGREES || east - west > MAX_BOX_DEGREES {
            "bbox may span at most 5 degrees in each direction; zoom in"
        } else {
            return Ok(());
        };
        Err(invalid("bbox", message))
    }
}

impl DraftFilters {
    fn check(self) -> Result<Filters> {
        let board_types = known(
            self.board_types,
            str::to_uppercase,
            &Board::ALL.map(|board| (board.as_str(), board)),
            |word, words| {
                invalid(
                    "filters.board_types",
                    format!("unknown board type {word:?}; expected one of {words}"),
                )
            },
        )?;
        let refundability = known(
            self.refundability,
            str::to_lowercase,
            &[
                Refundability::Refundable,
                Refundability::NonRefundable,
                Refundability::PartiallyRefundable,
            ]
            .map(|value| (value.as_str(), value)),
            |word, words| {
                invalid(
                    "filters.refundability",
                    format!("unknown refundability {word:?}; expected one of {words}"),
                )
            },
        )?;
        let is_reversed = |min: Option<f64>, max: Option<f64>| min.zip(max).is_some_and(|(min, max)| min > max);
        if is_reversed(self.price_min, self.price_max) {
            return Err(invalid("filters.price_min", "price_min must not exceed price_max"));
        }
        if is_reversed(self.star_min, self.star_max) {
            return Err(invalid("filters.star_min", "star_min must not exceed star_max"));
        }
        Ok(Filters {
            price_min: self.price_min,
            price_max: self.price_max,
            // A bound at the end of the scale limits nothing. Kept, it would drop every hotel whose
            // star is unknown.
            star_min: self.star_min.filter(|star| *star > 0.0 || star.is_nan()),
            star_max: self.star_max.filter(|star| *star < 5.0 || star.is_nan()),
            category: trimmed(self.category),
            amenities: trimmed(self.amenities),
            themes: trimmed(self.themes),
            tags: trimmed(self.tags),
            room_tags: trimmed(self.room_tags),
            refundable_only: self.refundable_only,
            breakfast_included: self.breakfast_included,
            board_types,
            refundability,
            suppliers: trimmed(self.suppliers).iter().map(|code| code.to_lowercase()).collect(),
            country_code: self.country_code.trim().to_owned(),
            city: self.city.trim().to_owned(),
            name_contains: self.name_contains.trim().to_owned(),
        })
    }
}

fn stay(checkin: &str, checkout: &str, today: Date) -> Result<(Date, Date, u32)> {
    let date = |text: &str, days: i64, field: &str| {
        if text.trim().is_empty() {
            Some(today.saturating_add(days.days()))
        } else {
            calendar_day(text)
        }
        .ok_or_else(|| invalid(field, format!("{field} must be YYYY-MM-DD")))
    };
    let checkin = date(checkin, DEFAULT_CHECKIN_DAYS, "checkin")?;
    let checkout = date(checkout, DEFAULT_CHECKIN_DAYS + DEFAULT_NIGHTS, "checkout")?;
    if checkout <= checkin {
        return Err(invalid("checkout", "checkout must be strictly after checkin"));
    }
    let nights = checkout.duration_since(checkin).as_hours() / 24;
    if nights > MAX_NIGHTS {
        return Err(invalid("checkout", format!("maximum stay is {MAX_NIGHTS} nights")));
    }
    Ok((checkin, checkout, nights as u32))
}

/// Refuses a stay that began before today. A date has no zone, so today is the day in UTC: a client
/// further east that searches after its midnight can still ask for the day before.
pub fn check_checkin(checkin: Date, now: Timestamp) -> Result<()> {
    let today = now.to_zoned_datetime(TimeZone::UTC).date();
    if checkin >= today {
        return Ok(());
    }
    let message =
        format!("CHECK-IN RULE VIOLATION: Check-in date {checkin} is in the past (earliest allowed: {today})");
    Err(ApiError::new(Code::RuleViolation, message).with_field("checkin"))
}

/// Reads exactly `YYYY-MM-DD`. jiff alone also takes shorter forms.
pub fn calendar_day(text: &str) -> Option<Date> {
    let is_exact = text.len() == 10
        && text.bytes().enumerate().all(|(at, byte)| match at {
            4 | 7 => byte == b'-',
            _ => byte.is_ascii_digit(),
        });
    is_exact.then(|| text.parse().ok()).flatten()
}

/// The requested rooms. `occupancies` describes them one by one; the three older fields give every
/// room the same guests. A caller that sends both must say the same in both.
fn party(
    occupancy: i64,
    children_ages: Vec<i64>,
    rooms: i64,
    occupancies: Vec<DraftRoom>,
) -> Result<Vec<RoomOccupancy>> {
    if occupancies.is_empty() {
        let adults = if occupancy <= 0 { 2 } else { occupancy };
        if adults > MAX_ADULTS {
            return Err(invalid(
                "occupancy",
                format!("occupancy must be between 1 and {MAX_ADULTS}"),
            ));
        }
        let children_ages = ages("children_ages", &children_ages)?;
        let rooms = usize::try_from(rooms.max(1)).unwrap_or(usize::MAX);
        if rooms > MAX_ROOMS {
            return Err(invalid("rooms", format!("rooms must be between 1 and {MAX_ROOMS}")));
        }
        let room = RoomOccupancy {
            adults: adults as u32,
            children_ages,
        };
        return Ok(vec![room; rooms]);
    }

    if occupancies.len() > MAX_ROOMS {
        return Err(invalid("occupancies", format!("at most {MAX_ROOMS} rooms")));
    }
    let party = occupancies.iter().enumerate().map(|(at, room)| {
        if room.adults < 1 || room.adults > MAX_ADULTS {
            return Err(invalid(
                format!("occupancies[{at}].adults"),
                format!("adults must be between 1 and {MAX_ADULTS}"),
            ));
        }
        Ok(RoomOccupancy {
            adults: room.adults as u32,
            children_ages: ages(&format!("occupancies[{at}].children_ages"), &room.children_ages)?,
        })
    });
    let party = party.collect::<Result<Vec<_>>>()?;

    let count = occupancies.len();
    let message = if rooms != 0 && usize::try_from(rooms) != Ok(count) {
        format!("rooms is {rooms} but occupancies names {count} rooms; send occupancies alone")
    } else if occupancy != 0 && occupancies.iter().any(|room| room.adults != occupancy) {
        "occupancy disagrees with occupancies; send occupancies alone".to_owned()
    } else if !children_ages.is_empty() && occupancies.iter().any(|room| room.children_ages != children_ages) {
        "children_ages disagrees with occupancies; send occupancies alone".to_owned()
    } else {
        return Ok(party);
    };
    Err(invalid("occupancies", message))
}

fn ages(field: &str, ages: &[i64]) -> Result<Vec<u32>> {
    if ages.len() > MAX_CHILDREN {
        return Err(invalid(field, format!("at most {MAX_CHILDREN} children per room")));
    }
    if ages.iter().any(|age| !(0..=MAX_CHILD_AGE).contains(age)) {
        return Err(invalid(
            field,
            format!("each age must be between 0 and {MAX_CHILD_AGE}"),
        ));
    }
    Ok(ages.iter().map(|age| *age as u32).collect())
}

/// The rooms of a query string: separated by `|`, each its adults and then, after a `-`, the ages of
/// its children (`2-8,1|1`).
fn rooms_of(text: &str) -> Result<Vec<DraftRoom>> {
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    let room = |part: &str| -> Option<DraftRoom> {
        let (adults, ages) = match part.trim().split_once('-') {
            Some((adults, ages)) => (adults, Some(ages)),
            None => (part, None),
        };
        let ages = ages.map(|ages| ages.split(',').map(|age| age.trim().parse().ok()).collect());
        Some(DraftRoom {
            adults: adults.trim().parse().ok()?,
            children_ages: ages.unwrap_or(Some(Vec::new()))?,
        })
    };
    text.split('|').map(room).collect::<Option<_>>().ok_or_else(|| {
        invalid(
            "occupancies",
            r#"occupancies must be rooms separated by "|", each adults[-age,age...], e.g. 2-8,1|1"#,
        )
    })
}

fn sort(text: &str) -> Result<Sort> {
    let word = text.trim().to_lowercase();
    if word.is_empty() {
        return Ok(Sort::default());
    }
    Sort::ALL.into_iter().find(|sort| sort.as_str() == word).ok_or_else(|| {
        let allowed = Sort::ALL.map(Sort::as_str).join(", ");
        invalid("sort", format!("unknown sort value {word:?}; allowed: {allowed}"))
    })
}

/// The values behind `texts`, each once, in the order they were sent. Blank ones are skipped, and
/// the first word that is not in `words` is refused.
fn known<T: Copy + PartialEq>(
    texts: Vec<String>,
    fold: fn(&str) -> String,
    words: &[(&str, T)],
    refuse: impl Fn(&str, &str) -> ApiError,
) -> Result<Vec<T>> {
    let mut values = Vec::new();
    for text in trimmed(texts) {
        let text = fold(&text);
        let Some((_, value)) = words.iter().find(|(word, _)| *word == text) else {
            let words: Vec<_> = words.iter().map(|(word, _)| *word).collect();
            return Err(refuse(&text, &words.join(", ")));
        };
        if !values.contains(value) {
            values.push(*value);
        }
    }
    Ok(values)
}

/// The texts without the space around them, and without the blank ones.
fn trimmed(texts: Vec<String>) -> Vec<String> {
    texts
        .into_iter()
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
        .collect()
}

fn invalid(field: impl Into<String>, message: impl Into<String>) -> ApiError {
    ApiError::invalid(message).with_field(field)
}
