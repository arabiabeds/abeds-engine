//! What an operator corrects of the map and which of our tax types the taxes of the suppliers are, compared with the Go
//! service. See `parity/goldens/geography`. Needs the clone `abeds_catalogue`: see `parity/goldens/catalogue`.

mod desk;
#[path = "../crates/search/tests/golden/mod.rs"]
#[allow(dead_code)]
mod golden;
#[path = "../crates/search/tests/made_up/mod.rs"]
mod made_up;
#[path = "desk/portal.rs"]
mod portal;
#[path = "desk/post.rs"]
mod post;

use abeds_search::SearchService;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

use crate::portal::{ask, clean, compare, cookie, set_up};

/// The tests use the same rows, so they take turns.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const ROWS: &str = include_str!("../parity/goldens/geography/rows.sql");

fn on_the_clone() -> Application {
    portal::app_at(include_str!("../parity/goldens/geography/recorded_at"))
}

async fn open(app: &Application) -> laravel::Result<()> {
    set_up(app).await?;
    desk::script(include_str!("../parity/goldens/geography/setup.sql")).await
}

#[laravel::test(app = on_the_clone)]
async fn operators_correct_the_map_and_the_taxes_as_in_the_go_service(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    let (steps, _) = compare(&app, "geography/requests.jsonl.gz", ROWS).await?;
    assert!(steps >= 2000, "{steps} steps");
    Ok(())
}

/// The Go service fails on a height, and takes the coordinate system out of the text.
#[laravel::test(app = on_the_clone)]
async fn an_outline_from_a_drawing_program_is_taken(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    let operator = cookie("parity-operator", None);
    let ring = json!([
        [39.0, 21.0, 277.5],
        [39.5, 21.0, 0.0],
        [39.5, 21.5, 0.0],
        [39.0, 21.0, 277.5]
    ]);
    let crs = json!({"type": "name", "properties": {"name": "EPSG:3857"}});
    let drawn = json!({"geometry": {"type": "Polygon", "coordinates": [ring], "crs": crs}});
    let request = "PUT /internal/v1/geography/destinations/parity-d-north/geometry";
    let (status, _) = ask(&app, &operator, request, &drawn).await;
    let region = "GET /internal/v1/geography/regions/parity-north";
    let (_, region) = ask(&app, &operator, region, &Value::Null).await;
    clean().await?;
    assert_eq!(status, 200);
    let flat = json!([[[[39, 21], [39.5, 21], [39.5, 21.5], [39, 21]]]]);
    assert_eq!(region["geometry"], json!({"type": "MultiPolygon", "coordinates": flat}));
    assert_eq!(region["geometry_override"], json!(true));
    Ok(())
}

/// An outline has its own limit, far above that of every other form.
#[laravel::test(app = on_the_clone)]
async fn a_large_outline_is_taken(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    let operator = cookie("parity-operator", None);
    let request = "PUT /internal/v1/geography/destinations/parity-d-north/geometry";
    let outline = |corners: i32| {
        let step = std::f64::consts::TAU / f64::from(corners);
        let corner = |at: i32| {
            let angle = f64::from(at % corners) * step;
            json!([39.8 + 0.1 * angle.cos(), 21.4 + 0.1 * angle.sin()])
        };
        let ring: Vec<Value> = (0..=corners).map(corner).collect();
        json!({"geometry": {"type": "Polygon", "coordinates": [ring]}})
    };
    let (large, too_large) = (outline(90_000), outline(120_000));
    assert!(large.to_string().len() > 3 << 20 && too_large.to_string().len() > 4 << 20);
    let (taken, _) = ask(&app, &operator, request, &large).await;
    let (refused, _) = ask(&app, &operator, request, &too_large).await;
    clean().await?;
    assert_eq!((taken, refused), (200, 400));
    Ok(())
}

/// What an operator says about a tax is in the next search, not in a minute.
#[laravel::test(app = on_the_clone)]
async fn a_mapped_tax_counts_at_once(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    let search = app.resolve::<SearchService>().await;
    let operator = cookie("parity-operator", None);
    let found = || {
        let labels = search.setup().tax_labels.clone();
        let (tax_type, category) = labels.find("parity-one", "Tourism Fee");
        (tax_type.to_owned(), category.to_owned())
    };
    let before = found();
    let mapping = json!({"supplier_code": "parity-one", "name": " Tourism Fee", "tax_type": "parity_city_tax"});
    ask(&app, &operator, "PUT /internal/v1/mapping/taxes/mappings", &mapping).await;
    let mapped = found();
    let request = "DELETE /internal/v1/mapping/taxes/mappings?supplier_code=PARITY-ONE&name=tourism%20fee";
    ask(&app, &operator, request, &Value::Null).await;
    let after = found();
    clean().await?;
    let none = (String::new(), "other".to_owned());
    assert_eq!(before, none);
    assert_eq!(mapped, ("parity_city_tax".to_owned(), "tax".to_owned()));
    assert_eq!(after, none);
    Ok(())
}
