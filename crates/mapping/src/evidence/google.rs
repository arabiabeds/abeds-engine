//! What Google finds when it is asked for a hotel.
//!
//! A search that asks for the ids of the places and for nothing else is free, and the id is the only thing of Google's that
//! may be kept. So [`FIELDS`] never grows: whatever else is in it is paid for and must not be stored.

use abeds_db::{Error, Result};
use laravel::http::client::{self, Backoff};
use laravel::prelude::*;
use serde::Deserialize;
use serde_json::json;

use super::pace::Pace;

const URL: &str = "https://places.googleapis.com/v1/places:searchText";
const FIELDS: &str = "places.id";
/// How many answers are kept. A pair whose best ones differ is no contradiction when one of them is among the others.
const ANSWERS: usize = 3;
/// Answers within so many metres of the property come first.
const NEIGHBOURHOOD_M: u32 = 2_000;

const PER_SECOND: u32 = 5;
const ATTEMPTS: u32 = 5;

/// Asks Google, not too fast. It has no `Debug`, because it holds a key.
pub struct Google {
    key: String,
    pace: Pace,
}

impl Google {
    /// `key` is that of the account that is asked for.
    pub fn new(key: &str) -> Result<Self> {
        if key.is_empty() {
            return Err(Error::msg(
                "GOOGLE_PLACES_API_KEY is not set, and Google answers nobody without a key",
            ));
        }
        Ok(Self {
            key: key.to_owned(),
            pace: Pace::new(PER_SECOND),
        })
    }

    /// The ids of the places that `text` describes, the best one first. `position` is where the property is, as latitude and
    /// longitude, when somebody knows.
    pub(super) async fn search(&self, text: &str, position: Option<(f64, f64)>) -> Result<Vec<String>> {
        #[derive(Deserialize)]
        struct Answer {
            #[serde(default)]
            places: Vec<Place>,
        }

        #[derive(Deserialize)]
        struct Place {
            #[serde(default)]
            id: String,
        }

        let mut question = json!({"textQuery": text, "includedType": "lodging", "pageSize": ANSWERS});
        if let Some((latitude, longitude)) = position {
            let centre = json!({"latitude": latitude, "longitude": longitude});
            question["locationBias"] = json!({"circle": {"center": centre, "radius": NEIGHBOURHOOD_M}});
        }
        self.pace.wait().await;
        let answer: Answer = client::post(URL)
            .header("x-goog-api-key", &self.key)
            .header("x-goog-fieldmask", FIELDS)
            .json(question)
            .timeout(15.seconds())
            .retry(ATTEMPTS, Backoff::exponential(1.seconds()))
            .retry_when(|error, _| may_pass(error))
            .ensure_successful()
            .await?
            .json()?;
        let ids = answer.places.into_iter().map(|place| place.id);
        Ok(ids.filter(|id| !id.is_empty()).take(ANSWERS).collect())
    }
}

/// Whether the same request can go well a little later.
pub(super) fn may_pass(error: &client::Error) -> bool {
    match error {
        client::Error::Connection(_) => true,
        client::Error::Status(response) => response.status() == 429 || response.status().is_server_error(),
        _ => false,
    }
}
