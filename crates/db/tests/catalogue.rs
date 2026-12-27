//! The reads of a search against what the Go service reads from the same database. Needs the clone
//! `abeds_catalogue`: see `parity/goldens/catalogue`.

use std::fmt::Display;
use std::fs::File;
use std::io::{BufRead as _, BufReader};
use std::path::Path;
use std::pin::pin;
use std::time::Duration;

use abeds_db::AmenityDictionary;
use abeds_db::destinations::{self, NamedPlace, Shape};
use abeds_db::hotels::{self, Cap, Hotel, Selection};
use abeds_db::properties::{self, Named};
use abeds_db::rooms;
use abeds_db::supplier_access::{self, Subject};
use abeds_db::{fx_rates, suppliers};
use flate2::read::GzDecoder;
use futures_util::future::{Either, join_all, select};
use laravel::db;
use laravel::{Application, Result};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest as _, Sha256};

/// Without `jit=off` PostgreSQL compiles the large selections anew each time, which takes several
/// times as long as running them.
const DATABASE: &str = "postgres://postgres@127.0.0.1:5435/abeds_catalogue?options=-c%20jit%3Doff";

fn app() -> Application {
    on(DATABASE)
}

fn read_only_app() -> Application {
    on(&format!("{DATABASE}%20-c%20default_transaction_read_only%3Don"))
}

/// An empty database of its own, for what must not be done to the clone.
fn empty_app() -> Application {
    Application::configure()
        .with_migrations(abeds_db::migrations())
        .with_schema(abeds_db::schema())
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "postgres://postgres@127.0.0.1:5435/abeds_test")
        .refresh_database()
        .create()
}

fn on(url: &str) -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", url)
        .create()
}

#[laravel::test(app = app)]
async fn a_text_names_the_same_place() -> Result<()> {
    for golden in recorded("find_by_name") {
        let found = destinations::find_by_name(golden.text("text")).await?;
        let row = |place| match place {
            NamedPlace::Region { region_id, label } => row(&[&"region", &label, &region_id]),
            NamedPlace::City { city, label } => row(&[&"city", &label, &city]),
            NamedPlace::Property { property_id, label } => row(&[&"property", &label, &property_id]),
        };
        golden.check(&found.into_iter().map(row).collect::<Vec<_>>());
    }
    for golden in recorded("of_region") {
        let found = destinations::of_region(golden.text("region_id")).await?;
        let shape = |shape| match shape {
            None => "none",
            Some(Shape::Outline) => "outline",
            Some(Shape::Radius) => "radius",
        };
        golden.check(
            &found
                .map(|place| row(&[&place.destination_id, &shape(place.shape), &place.label]))
                .into_iter()
                .collect::<Vec<_>>(),
        );
    }
    Ok(())
}

#[laravel::test(app = app)]
async fn a_destination_holds_the_same_hotels_and_its_outline_is_cut_the_same() -> Result<()> {
    db::query!("DELETE FROM own_portal.destination_polygon_parts")
        .statement()
        .await?;
    for golden in recorded("in_destination") {
        golden.check(&selection_rows(&in_destination(&golden).await?));
    }
    for golden in recorded("parts") {
        golden.check(&parts(golden.text("destination_id")).await?);
    }
    Ok(())
}

#[laravel::test(app = read_only_app)]
async fn an_outline_that_cannot_be_cut_holds_the_same_hotels() -> Result<()> {
    for golden in recorded("in_uncut_destination") {
        golden.check(&selection_rows(&in_destination(&golden).await?));
        assert!(parts(golden.text("destination_id")).await?.is_empty());
    }
    Ok(())
}

/// On the clone and not on an empty database, because a test with a database of its own has only one
/// connection, and this one needs a second.
#[laravel::test(app = app)]
async fn an_outline_replaced_while_it_is_cut_leaves_no_old_pieces() -> Result<()> {
    let remove = async || {
        db::query!("DELETE FROM own_portal.destinations WHERE destination_id = 'replaced'")
            .statement()
            .await
    };
    remove().await?;
    db::query!(
        "INSERT INTO own_portal.destinations (destination_id, geometry)
         VALUES ('replaced', ST_Multi(ST_MakeEnvelope(55.1, 25, 55.3, 25.2, 4326))::geography)"
    )
    .insert()
    .await?;

    let mut tx = db::begin().await?;
    db::query!(
        tx,
        "UPDATE own_portal.destinations SET geometry = ST_Multi(ST_MakeEnvelope(46.6, 24.6, 46.8, 24.8, 4326))::geography
         WHERE destination_id = 'replaced'"
    )
    .update()
    .await?;
    // The search has to wait for the new outline. One that does not is done before the commit.
    let search = || hotels::in_destination("replaced", Shape::Outline, Cap::new(0), None);
    let (first, waiting) = (pin!(search()), pin!(a_cut_waits()));
    let first = match select(first, waiting).await {
        Either::Left(_) => None,
        Either::Right((_, first)) => Some(first),
    };
    tx.commit().await?;
    if let Some(first) = first {
        first.await?;
    }

    let found = search().await?;
    remove().await?;
    let new = hotels::in_viewport(24.6, 46.6, 24.8, 46.8, Cap::new(0), None).await?;
    assert_eq!(found.inside, new.inside);
    Ok(())
}

#[laravel::test(app = empty_app)]
async fn searches_find_the_hotel_while_its_pieces_come_and_go() -> Result<()> {
    db::query!("INSERT INTO own_portal.hotels (hotel_id, latitude, longitude) VALUES ('H1', 10.5, 20.5)")
        .insert()
        .await?;
    // So many corners that cutting takes longer than the searches need to arrive.
    db::query!(
        "INSERT INTO own_portal.destinations (destination_id, geometry)
         VALUES ('D1', ST_Multi(ST_Buffer(ST_SetSRID(ST_MakePoint(20.5, 10.5), 4326), 1, 5000))::geography)"
    )
    .insert()
    .await?;

    for _ in 0..4 {
        let drops = (0..12).map(async |time| {
            tokio::time::sleep(Duration::from_millis(time * 11)).await;
            db::query!("DELETE FROM own_portal.destination_polygon_parts")
                .statement()
                .await
        });
        let searches = (0..60).map(async |time| {
            tokio::time::sleep(Duration::from_millis(time * 2)).await;
            hotels::in_destination("D1", Shape::Outline, Cap::new(0), None).await
        });
        let (dropped, found) = tokio::join!(join_all(drops), join_all(searches));
        dropped.into_iter().collect::<Result<Vec<_>>>()?;
        for selection in found {
            assert_eq!(selection?.inside, 1);
        }
    }
    Ok(())
}

#[laravel::test(app = app)]
async fn a_point_and_a_viewport_hold_the_same_hotels() -> Result<()> {
    for golden in recorded("near_point") {
        let [latitude, longitude, radius_m] =
            ["latitude", "longitude", "radius_m"].map(|name| golden.number(name).unwrap());
        let suppliers = golden.suppliers();
        let found = hotels::near_point(latitude, longitude, radius_m, golden.cap(), suppliers.as_deref()).await?;
        golden.check(&selection_rows(&found));
    }
    for golden in recorded("in_viewport") {
        let [south, west, north, east] = ["south", "west", "north", "east"].map(|name| golden.number(name).unwrap());
        let suppliers = golden.suppliers();
        let found = hotels::in_viewport(south, west, north, east, golden.cap(), suppliers.as_deref()).await?;
        golden.check(&selection_rows(&found));
    }
    Ok(())
}

#[laravel::test(app = app)]
async fn ids_lead_to_the_same_hotels_and_members() -> Result<()> {
    for golden in recorded("by_ids") {
        let found = hotels::by_ids(&golden.ids().await?, golden.cap(), golden.suppliers().as_deref()).await?;
        golden.check(&hotel_rows(found.len(), &found));
    }
    for golden in recorded("of_properties") {
        let found = hotels::of_properties(&golden.ids().await?, golden.suppliers().as_deref()).await?;
        golden.check(&hotel_rows(found.len(), &found));
    }
    for golden in recorded("members") {
        let members = hotels::members(&golden.ids().await?).await?;
        let row = |member: &hotels::Member| {
            row(&[
                &member.hotel_id,
                &member.property_id,
                &member.is_primary,
                &member.supplier_id,
                &member.supplier_organization_id,
                &member.supplier_code,
                &member.country_code,
            ])
        };
        golden.check(&members.iter().map(row).collect::<Vec<_>>());
    }
    Ok(())
}

#[laravel::test(app = app)]
async fn a_filter_describes_the_same_properties() -> Result<()> {
    for golden in recorded("ids_of") {
        let suppliers = golden.suppliers();
        let named = Named {
            city: golden.text("city"),
            country_code: golden.text("country_code"),
            name_contains: golden.text("name_contains"),
            star_min: golden.number("star_min"),
            star_max: golden.number("star_max"),
            suppliers: suppliers.as_deref(),
        };
        let found = properties::ids_of(&named, golden.cap()).await?;
        // A full table scan starts wherever another one is at the moment, so which ids a cap leaves
        // differs from run to run, on both sides.
        if golden.count == golden.cap().get() {
            assert_eq!(found.len(), golden.count, "{named:?}");
        } else {
            golden.check(&found);
        }
    }
    let everything = Named {
        star_min: Some(3.0),
        ..Named::default()
    };
    assert!(properties::ids_of(&everything, Cap::new(10)).await.is_err());
    Ok(())
}

#[laravel::test(app = app)]
async fn properties_have_the_same_content_and_images() -> Result<()> {
    for golden in recorded("properties") {
        let found = properties::by_ids(&golden.ids().await?).await?;
        let row = |property: &properties::Property| {
            row(&[
                &property.property_id,
                &property.name,
                &property.category_name,
                &property.address,
                &property.city,
                &property.country_code,
                &optional(property.latitude),
                &optional(property.longitude),
                &optional(property.star),
                &property.amenity_names.join("; "),
            ])
        };
        golden.check(&found.iter().map(row).collect::<Vec<_>>());
    }
    for golden in recorded("images") {
        let found = properties::images(&golden.ids().await?).await?;
        let mut rows: Vec<String> = found
            .into_iter()
            .map(|(property_id, images)| {
                let mut fields = vec![property_id, images.len().to_string()];
                for image in images {
                    fields.extend([image.url, image.caption, image.hero.to_string(), image.category]);
                }
                fields.join(" | ")
            })
            .collect();
        rows.sort_unstable();
        golden.check(&rows);
    }
    Ok(())
}

#[laravel::test(app = app)]
async fn rooms_have_the_same_content() -> Result<()> {
    let dictionary = AmenityDictionary::default();
    for golden in recorded("rooms") {
        // Go reads all rooms of a property, and this crate only the rooms that are asked for.
        let property_ids = golden.ids().await?.join(",");
        let room_ids: Vec<String> = db::query!(
            "SELECT room_id FROM own_portal.rooms WHERE property_id = ANY(string_to_array({property_ids}, ','))"
        )
        .select_as()
        .await?;
        let found = rooms::by_ids(&room_ids, &dictionary).await?;
        let row = |room: &rooms::Room| {
            row(&[
                &room.property_id,
                &room.room_id,
                &room.name,
                &room.category,
                &room.bed_summary,
                &room.max_occupancy,
                &room.view_type,
                &room.tags.join("; "),
                &room.amenity_names.join("; "),
            ])
        };
        golden.check(&found.iter().map(row).collect::<Vec<_>>());
    }
    for golden in recorded("canonical_ids") {
        let found = rooms::canonical_ids(&golden.ids().await?).await?;
        let mut rows: Vec<String> = found.iter().map(|(source, room)| row(&[source, room])).collect();
        rows.sort_unstable();
        golden.check(&rows);
    }
    Ok(())
}

#[laravel::test(app = app)]
async fn rates_suppliers_and_rules_are_the_same() -> Result<()> {
    for golden in recorded("fx_rates") {
        let rates = fx_rates::all().await?;
        let newest = rates.iter().map(|rate| rate.updated_at.as_microsecond()).max();
        let mut rows = vec![newest.unwrap().to_string()];
        rows.extend(rates.iter().map(|rate| row(&[&rate.currency_code, &rate.per_usd])));
        golden.check(&rows);
    }
    for golden in recorded("suppliers") {
        let suppliers = suppliers::all().await?;
        let row = |supplier: &suppliers::Supplier| row(&[&supplier.code, &supplier.active, &supplier.priority]);
        golden.check(&suppliers.iter().map(row).collect::<Vec<_>>());
    }
    for golden in recorded("supplier_access") {
        let access = supplier_access::load().await?;
        let mut rows = Vec::new();
        for client in &access.clients {
            let codes = &client.supplier_codes;
            rows.push(row(&[&"client", &client.api_key, &codes.len(), &codes.join("; ")]));
        }
        for agency in &access.agencies {
            rows.push(row(&[
                &"agency",
                &agency.id,
                &agency.parent_id.unwrap_or_default(),
                &agency.supplier_codes.is_some(),
                &agency.supplier_codes.as_deref().unwrap_or_default().join("; "),
                &agency.country_code.as_deref().unwrap_or_default(),
            ]));
        }
        for account in &access.accounts {
            let (api_key, agency_id) = match &account.subject {
                Subject::Client { api_key } => (api_key.as_str(), 0),
                Subject::Agency { id } => ("", *id),
            };
            rows.push(row(&[
                &"account",
                &api_key,
                &agency_id,
                &account.supplier_code,
                &account.account_id,
            ]));
        }
        for client in &access.client_countries {
            rows.push(row(&[&"country", &client.api_key, &client.country_code]));
        }
        rows.sort_unstable();
        golden.check(&rows);
    }
    Ok(())
}

async fn in_destination(golden: &Golden) -> Result<Selection> {
    let shape = match golden.text("shape") {
        "outline" => Shape::Outline,
        _ => Shape::Radius,
    };
    let suppliers = golden.suppliers();
    hotels::in_destination(golden.text("destination_id"), shape, golden.cap(), suppliers.as_deref()).await
}

async fn parts(destination_id: &str) -> Result<Vec<String>> {
    db::query!(
        "SELECT part_no || ' ' || md5(ST_AsEWKB(part)) FROM own_portal.destination_polygon_parts
         WHERE destination_id = {destination_id} ORDER BY part_no"
    )
    .select_as()
    .await
}

async fn a_cut_waits() -> Result<()> {
    loop {
        let waits = db::query!(
            "SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE datname = current_database()
                            AND wait_event_type = 'Lock' AND query LIKE '%FOR NO KEY UPDATE%')"
        );
        if waits.scalar::<bool>().await? == Some(true) {
            return Ok(());
        }
    }
}

/// One recorded call: its arguments, and the rows Go read.
#[derive(Deserialize)]
struct Golden {
    call: String,
    args: Value,
    count: usize,
    sha256: String,
    /// The first rows, so that a difference can be seen and not only counted.
    first: Vec<String>,
}

fn recorded(call: &str) -> Vec<Golden> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../parity/goldens/catalogue/reads.jsonl.gz");
    let lines = BufReader::new(GzDecoder::new(File::open(path).unwrap())).lines();
    let goldens: Vec<Golden> = lines
        .map(|line| serde_json::from_str(&line.unwrap()).unwrap())
        .filter(|golden: &Golden| golden.call == call)
        .collect();
    assert!(!goldens.is_empty(), "nothing is recorded for {call}");
    goldens
}

impl Golden {
    #[track_caller]
    fn check(&self, rows: &[String]) {
        let Self {
            call,
            args,
            count,
            sha256,
            first,
        } = self;
        assert_eq!(rows[..rows.len().min(first.len())], first[..], "{call} {args}");
        assert_eq!(rows.len(), *count, "{call} {args}");
        let hash = hex::encode(Sha256::digest(rows.join("\n")));
        assert_eq!(hash, *sha256, "a later row differs: {call} {args}");
    }

    fn text(&self, name: &str) -> &str {
        self.args[name].as_str().unwrap()
    }

    fn number(&self, name: &str) -> Option<f64> {
        self.args[name].as_f64()
    }

    fn cap(&self) -> Cap {
        Cap::new(self.args["cap"].as_i64().unwrap())
    }

    fn suppliers(&self) -> Option<Vec<String>> {
        serde_json::from_value(self.args["suppliers"].clone()).unwrap()
    }

    /// The ids its recorded statement picks.
    async fn ids(&self) -> Result<Vec<String>> {
        let sql = db::AssertSqlSafe(self.text("ids").to_owned());
        db::default_connection()?.query(sql).select_as().await
    }
}

fn selection_rows(selection: &Selection) -> Vec<String> {
    hotel_rows(selection.inside, &selection.hotels)
}

fn hotel_rows(inside: usize, hotels: &[Hotel]) -> Vec<String> {
    let row = |hotel: &Hotel| {
        row(&[
            &hotel.hotel_id,
            &hotel.name,
            &hotel.city,
            &hotel.country_code,
            &hotel.latitude,
            &hotel.longitude,
            &hotel.star_rating,
        ])
    };
    std::iter::once(inside.to_string())
        .chain(hotels.iter().map(row))
        .collect()
}

fn row(fields: &[&dyn Display]) -> String {
    let fields: Vec<String> = fields.iter().map(|field| field.to_string()).collect();
    fields.join(" | ")
}

fn optional(number: Option<f64>) -> String {
    number.map_or_else(|| "null".to_owned(), |number| number.to_string())
}
