//! `own_portal.properties`: a supplier's hotel as that supplier describes it.
//!
//! What the customer sees of a hotel is the content of the property whose rates won its price. A
//! search reads it for many properties at a time ([`by_ids`]), and the images apart from the rest:
//! they lie in the supplier's whole document, which costs nearly all of the read, and only a hotel
//! that has a price shows them.
//!
//! The content pages read a list of all properties ([`page`], [`count`]) and one property with
//! everything the supplier sent ([`detail`]).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use abeds_foundation::decode::decode;
use abeds_foundation::json::{self, Any};
use laravel::Result;
use laravel::db::{self, AssertSqlSafe, Builder, FromRow, Row, col};
use serde::Deserialize;

use crate::amenities;
use crate::hotels::Cap;
use crate::pattern;
use crate::text_array::TextArray;

#[derive(Clone, Debug, PartialEq)]
pub struct Property {
    pub property_id: String,
    pub name: String,
    pub category_name: String,
    pub address: String,
    pub city: String,
    pub country_code: String,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub star: Option<f64>,
    /// In the supplier's wording, sorted.
    pub amenity_names: Vec<Arc<str>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Image {
    pub url: String,
    pub caption: String,
    pub hero: bool,
    /// The supplier's category code. An image without one says `<nil>`: that is what the Go service
    /// answers, and partners get the same text.
    pub category: String,
}

/// What a price is made up from in test mode.
#[derive(Clone, Debug, PartialEq, db::FromRow)]
pub struct Head {
    pub property_id: String,
    pub star: Option<f64>,
    /// Empty for a property that no supplier owns.
    pub supplier_code: String,
}

/// Properties by what they are called and where they are. Texts are compared without case; an empty
/// one filters nothing.
#[derive(Clone, Debug, Default)]
pub struct Named<'a> {
    pub city: &'a str,
    pub country_code: &'a str,
    /// Any part of the name.
    pub name_contains: &'a str,
    pub star_min: Option<f64>,
    pub star_max: Option<f64>,
    /// Only properties whose hotel is sold by one of these: see [`hotels`](crate::hotels).
    pub suppliers: Option<&'a [String]>,
}

/// The content of properties, by id. Unknown ids are left out.
pub async fn by_ids<T: AsRef<str>>(property_ids: &[T]) -> Result<Vec<Property>> {
    #[derive(db::FromRow)]
    struct Row {
        property_id: String,
        name: String,
        category_name: String,
        address: String,
        city: String,
        country_code: String,
        latitude: Option<f64>,
        longitude: Option<f64>,
        star: Option<f64>,
        amenities: Option<String>,
    }

    let property_ids = TextArray(property_ids);
    let rows: Vec<Row> = db::query!(
        "SELECT p.property_id, p.name, coalesce(p.category_name, '') AS category_name,
                coalesce(p.address_line1, '') AS address, coalesce(p.city, '') AS city,
                coalesce(p.country_code, '') AS country_code,
                p.latitude::float8 AS latitude, p.longitude::float8 AS longitude,
                own_portal.effective_star(p.star_rating, p.rating_value)::float8 AS star,
                p.amenities::text AS amenities
         FROM own_portal.properties p
         WHERE p.property_id = ANY({property_ids}::text[])"
    )
    .select_as()
    .await?;
    let read = |row: Row| Property {
        property_id: row.property_id,
        name: row.name,
        category_name: row.category_name,
        address: row.address,
        city: row.city,
        country_code: row.country_code,
        latitude: row.latitude,
        longitude: row.longitude,
        star: row.star,
        amenity_names: row.amenities.as_deref().map(amenities::names).unwrap_or_default(),
    };
    let mut properties: Vec<_> = rows.into_iter().map(read).collect();
    properties.sort_unstable_by(|a, b| a.property_id.cmp(&b.property_id));
    Ok(properties)
}

pub async fn head(property_id: &str) -> Result<Option<Head>> {
    db::query!(
        "SELECT p.property_id, own_portal.effective_star(p.star_rating, p.rating_value)::float8 AS star,
                coalesce(s.code, '') AS supplier_code
         FROM own_portal.properties p
         LEFT JOIN own_portal.suppliers s ON s.id = p.supplier_id
         WHERE p.property_id = {property_id}"
    )
    .select_one_as()
    .await
}

/// Where a property is, as latitude and longitude. The inner `None` is a property whose position nobody knows.
pub async fn position(property_id: &str) -> Result<Option<Option<(f64, f64)>>> {
    let position: Option<(Option<f64>, Option<f64>)> = db::query!(
        "SELECT latitude::float8, longitude::float8 FROM own_portal.properties WHERE property_id = {property_id}"
    )
    .select_one_as()
    .await?;
    Ok(position.map(|(latitude, longitude)| latitude.zip(longitude)))
}

/// The names a booking shows: that of the property and those of its rooms, by room id. What the
/// catalogue does not know is left out, because a supplier also sells rooms we never listed.
pub async fn names(property_id: &str, room_ids: &[&str]) -> Result<(String, HashMap<String, String>)> {
    let property = db::query!("SELECT coalesce(name, '') FROM own_portal.properties WHERE property_id = {property_id}")
        .scalar::<String>()
        .await?;
    let room_ids = TextArray(room_ids);
    let rooms: Vec<(String, String)> = db::query!(
        "SELECT room_id, name FROM own_portal.rooms
         WHERE property_id = {property_id} AND room_id = ANY({room_ids}::text[])"
    )
    .select_as()
    .await?;
    Ok((property.unwrap_or_default(), rooms.into_iter().collect()))
}

/// The ids of the properties `named` describes, sorted, at most `cap` of them. Which ones a cap
/// leaves is up to the database.
///
/// Fails without a city, a country and a name: stars and suppliers alone would read every property
/// we hold.
pub async fn ids_of(named: &Named<'_>, cap: Cap) -> Result<Vec<String>> {
    let &Named {
        city,
        country_code,
        name_contains,
        star_min,
        star_max,
        suppliers,
    } = named;
    if city.is_empty() && country_code.is_empty() && name_contains.is_empty() {
        return Err(laravel::Error::msg(
            "properties are looked up by a city, a country or a name",
        ));
    }

    let mut query = db::table("own_portal.properties as p");
    if !city.is_empty() {
        query = query.filter(db::raw!("lower(p.city) = lower({city})"));
    }
    if !country_code.is_empty() {
        query = query.filter(db::raw!("upper(p.country_code) = upper({country_code})"));
    }
    if !name_contains.is_empty() {
        query = query.filter(col("p.name").contains(name_contains));
    }
    query = by_star(query, star_min, star_max);
    if let Some(suppliers) = suppliers.map(TextArray) {
        query = query.filter(db::raw!(
            "EXISTS (SELECT 1 FROM own_portal.hotel_members pm
                     JOIN own_portal.hotel_members sm ON sm.hotel_id = pm.hotel_id
                     JOIN own_portal.properties sp ON sp.property_id = sm.property_id
                     JOIN own_portal.suppliers ss ON ss.id = sp.supplier_id
                     WHERE pm.property_id = p.property_id AND ss.code = ANY({suppliers}::text[]))"
        ));
    }
    let mut ids: Vec<String> = query.limit(cap.get() as u64).pluck("p.property_id").await?;
    ids.sort_unstable();
    Ok(ids)
}

fn by_star(mut query: Builder, star_min: Option<f64>, star_max: Option<f64>) -> Builder {
    // The numbers are bound as text: as doubles they would not be compared with the indexed value.
    if let Some(star) = star_min.map(|star| star.to_string()) {
        query = query.filter(db::raw!(
            "own_portal.effective_star(p.star_rating, p.rating_value) >= {star}::numeric"
        ));
    }
    if let Some(star) = star_max.map(|star| star.to_string()) {
        query = query.filter(db::raw!(
            "own_portal.effective_star(p.star_rating, p.rating_value) <= {star}::numeric"
        ));
    }
    query
}

/// The properties in a country that belong to a hotel of ours, by their ids. Without suppliers those of all of them.
pub async fn in_country(country_code: &str, suppliers: &[String]) -> Result<Vec<String>> {
    let every = suppliers.is_empty();
    let suppliers = TextArray(suppliers);
    db::query!(
        "SELECT p.property_id
         FROM own_portal.properties p
         JOIN own_portal.hotel_members m ON m.property_id = p.property_id
         JOIN own_portal.suppliers s ON s.id = p.supplier_id
         WHERE p.country_code = {country_code} AND ({every} OR s.code = ANY({suppliers}::text[]))
         ORDER BY p.property_id"
    )
    .select_as()
    .await
}

/// The first six images of properties, as many as a search shows. A property without any has an
/// empty list, an unknown one no entry.
pub async fn images<T: AsRef<str>>(property_ids: &[T]) -> Result<HashMap<String, Vec<Image>>> {
    #[derive(db::FromRow)]
    struct Row {
        property_id: String,
        images: Option<String>,
    }

    let property_ids = TextArray(property_ids);
    let rows: Vec<Row> = db::query!(
        "SELECT p.property_id,
                (SELECT jsonb_agg(e) FROM (SELECT e FROM jsonb_array_elements(p.raw_payload->'images') e LIMIT 6) s)::text
                    AS images
         FROM own_portal.properties p
         WHERE p.property_id = ANY({property_ids}::text[])"
    )
    .select_as()
    .await?;
    let images = |row: Row| {
        (
            row.property_id,
            row.images.as_deref().map(read_images).unwrap_or_default(),
        )
    };
    Ok(rows.into_iter().map(images).collect())
}

/// An image as Expedia describes it. Our importers bring the other suppliers' into the same shape.
#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct StoredImage {
    caption: String,
    hero_image: bool,
    category: Option<Any>,
    links: BTreeMap<String, Link>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Link {
    href: String,
}

/// One image that cannot be read leaves the property without any.
pub(crate) fn read_images(document: &str) -> Vec<Image> {
    to_images(decode(document.as_bytes()).unwrap_or_default())
}

/// The images that have a link, in their largest size.
pub(crate) fn to_images(images: Vec<StoredImage>) -> Vec<Image> {
    let image = |mut image: StoredImage| {
        let url = ["1000px", "350px", "70px"]
            .into_iter()
            .filter_map(|size| image.links.remove(size))
            .map(|link| link.href)
            .find(|url| !url.is_empty())?;
        Some(Image {
            url,
            caption: image.caption,
            hero: image.hero_image,
            category: match image.category {
                None | Some(Any::Null) => "<nil>".to_owned(),
                Some(Any::String(category)) => category,
                Some(category) => json::to_raw(&category).map_or_else(|_| String::new(), |text| text.get().to_owned()),
            },
        })
    };
    images.into_iter().filter_map(image).collect()
}

/// One property as a list shows it. A text the supplier left out is empty.
#[derive(Clone, Debug, PartialEq, db::FromRow)]
pub struct Summary {
    pub property_id: String,
    pub name: String,
    pub category_id: String,
    pub category_name: String,
    pub address: String,
    pub city: String,
    pub state_province: String,
    pub postal_code: String,
    pub country_code: String,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub star: Option<f64>,
    pub phone: String,
    pub checkin_begin: String,
    pub checkin_end: String,
    pub checkout_time: String,
    pub chain_name: String,
    pub brand_name: String,
}

/// The columns of a [`Summary`].
const SUMMARY: &str = "p.property_id, p.name, coalesce(p.category_id, '') AS category_id,
    coalesce(p.category_name, '') AS category_name, coalesce(p.address_line1, '') AS address,
    coalesce(p.city, '') AS city, coalesce(p.state_province, '') AS state_province,
    coalesce(p.postal_code, '') AS postal_code, coalesce(p.country_code, '') AS country_code,
    p.latitude::float8 AS latitude, p.longitude::float8 AS longitude,
    own_portal.effective_star(p.star_rating, p.rating_value)::float8 AS star,
    coalesce(p.phone, '') AS phone, coalesce(p.checkin_begin, '') AS checkin_begin,
    coalesce(p.checkin_end, '') AS checkin_end, coalesce(p.checkout_time, '') AS checkout_time,
    coalesce(p.chain_name, '') AS chain_name, coalesce(p.brand_name, '') AS brand_name";

/// A property of a list, with the first image of its document.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub summary: Summary,
    /// Empty when there is none in the size a list shows.
    pub image: String,
}

impl FromRow for Listed {
    fn from_row(row: &Row) -> Result<Self> {
        Ok(Self {
            summary: Summary::from_row(row)?,
            image: row.try_get::<Option<String>>("image")?.unwrap_or_default(),
        })
    }
}

/// What a list of properties is narrowed by. An empty text or list filters nothing.
#[derive(Clone, Copy, Debug, Default)]
pub struct Filter<'a> {
    pub property_ids: &'a [String],
    /// A part of the name or of the city, or a whole property id.
    pub text: &'a str,
    pub city: &'a str,
    pub country_code: &'a str,
    pub star_min: Option<f64>,
    pub star_max: Option<f64>,
}

impl Filter<'_> {
    pub fn is_empty(&self) -> bool {
        let texts = [self.text, self.city, self.country_code];
        let stars = [self.star_min, self.star_max];
        self.property_ids.is_empty() && texts.iter().all(|text| text.is_empty()) && stars == [None, None]
    }

    fn query(&self) -> Builder {
        let mut query = db::table("own_portal.properties as p");
        if !self.property_ids.is_empty() {
            let property_ids = TextArray(self.property_ids);
            query = query.filter(db::raw!("p.property_id = ANY({property_ids}::text[])"));
        }
        if !self.text.is_empty() {
            let (text, part) = (self.text, pattern::containing(self.text));
            query = query.filter(db::raw!(
                "p.name ILIKE {part} OR p.city ILIKE {part} OR p.property_id = {text}"
            ));
        }
        if !self.city.is_empty() {
            let city = self.city;
            query = query.filter(db::raw!("lower(p.city) = lower({city})"));
        }
        if !self.country_code.is_empty() {
            let country_code = self.country_code;
            query = query.filter(db::raw!("upper(p.country_code) = upper({country_code})"));
        }
        by_star(query, self.star_min, self.star_max)
    }
}

/// How many properties a filter leaves. Without one this reads the whole table, for seconds on a
/// cold cache.
pub async fn count(filter: &Filter<'_>) -> Result<u64> {
    filter.query().count().await
}

/// Where a page of a list starts.
#[derive(Clone, Copy, Debug)]
pub enum Start<'a> {
    /// The database reads and drops everything before it, so a far one is slow.
    Offset(u64),
    /// Behind this property, as fast at the end of the list as at its start.
    After(&'a str),
}

/// One page of the properties, by id.
pub async fn page(filter: &Filter<'_>, start: Start<'_>, limit: u64) -> Result<Vec<Listed>> {
    let query = match start {
        Start::Offset(offset) => filter.query().offset(offset),
        Start::After(property_id) => filter.query().filter(db::raw!("p.property_id > {property_id}")),
    };
    let image = db::raw!(
        "(SELECT e->'links'->'1000px'->>'href' FROM jsonb_array_elements(p.raw_payload->'images') e LIMIT 1) AS image"
    );
    query
        .select((db::raw!(AssertSqlSafe(SUMMARY)), image))
        .order_by("p.property_id")
        .limit(limit)
        .get()
        .await
}

/// One property with everything its supplier sent.
#[derive(Clone, Debug)]
pub struct Detail {
    pub summary: Summary,
    /// In the supplier's wording, by the supplier's code.
    pub amenities: BTreeMap<String, String>,
    pub policies: BTreeMap<String, Any>,
    pub fees: BTreeMap<String, Any>,
    pub spoken_languages: Vec<String>,
    pub images: Vec<Image>,
    /// See [`document`].
    pub document: String,
}

impl FromRow for Detail {
    fn from_row(row: &Row) -> Result<Self> {
        let text = |column| Ok::<_, laravel::Error>(row.try_get::<Option<String>>(column)?.unwrap_or_default());
        let object = |column| Ok::<_, laravel::Error>(serde_json::from_str(&text(column)?).unwrap_or_default());
        let document = text("document")?;
        Ok(Self {
            summary: Summary::from_row(row)?,
            amenities: amenities::by_code(&text("amenities")?),
            policies: object("policies")?,
            fees: object("fees")?,
            spoken_languages: serde_json::from_str(&text("spoken_languages")?).unwrap_or_default(),
            images: all_images(&document),
            document,
        })
    }
}

/// The document a supplier sent for a property, as we answer it. What changes in it without the
/// content changing is stored in a column of its own and put back here.
const DOCUMENT: &str = "(CASE WHEN p.payload_meta IS NULL THEN p.raw_payload
     ELSE (p.raw_payload - '{dates,rank}'::text[]) || p.payload_meta END)::text AS document";

/// The content of a property, or `None` when we do not know it.
pub async fn detail(property_id: &str) -> Result<Option<Detail>> {
    let columns = (
        db::raw!(AssertSqlSafe(SUMMARY)),
        db::raw!(
            "p.amenities::text AS amenities, p.policies::text AS policies, p.fees::text AS fees,
             to_jsonb(p.spoken_languages)::text AS spoken_languages"
        ),
        db::raw!(AssertSqlSafe(DOCUMENT)),
    );
    known(property_id).select(columns).first().await
}

/// The document of a property: `None` when we do not know the property, and an empty text when its
/// supplier sent none.
pub async fn document(property_id: &str) -> Result<Option<String>> {
    let document = known(property_id).select([db::raw!(AssertSqlSafe(DOCUMENT))]);
    let document: Option<Option<String>> = document.first().await?;
    Ok(document.map(Option::unwrap_or_default))
}

fn known(property_id: &str) -> Builder {
    db::table("own_portal.properties as p").filter(col("p.property_id").eq(property_id))
}

fn all_images(document: &str) -> Vec<Image> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Document {
        images: Vec<StoredImage>,
    }

    let document: Document = decode(document.as_bytes()).unwrap_or_default();
    to_images(document.images)
}
