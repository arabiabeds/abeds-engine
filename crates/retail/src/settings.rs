//! What an operator can set for the retail site.
//!
//! The settings are read for every search, so a change counts from the next one on. A stored text that makes no sense
//! counts as not stored: a slip of the operator must not stop every agency from searching.

use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::str::FromStr;
use std::time::Duration;

use abeds_db::{Result, retail_settings};
use abeds_foundation::error::ApiError;
use jiff::SignedDuration;
use laravel::db;
use serde::{Deserialize, Serialize};

use crate::{OperatorDesk, refused};

const MARKUP: &str = "default_markup_percent";
const BUFFER: &str = "cancel_buffer_hours";
const VAT: &str = "proforma_vat_percent";
const STAGES: &str = "search_stage_timeouts_ms";

/// Two weeks.
const MAX_CANCEL_BUFFER_HOURS: i64 = 14 * 24;
const STAGE_MS: RangeInclusive<u64> = 1_000..=30_000;
const MAX_STAGES: usize = 5;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Settings {
    /// What we earn on a root agency that has no commission of its own.
    pub default_markup_percent: f64,
    /// How much earlier than for us free cancellation ends for the agency.
    pub cancel_buffer: SignedDuration,
    /// What a proforma adds as VAT. With 0 there is not a word about it.
    pub proforma_vat_percent: f64,
    /// How long the suppliers get, step by step: whoever can answer early is asked once for each.
    pub search_stages: Vec<Duration>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_markup_percent: 0.0,
            cancel_buffer: SignedDuration::from_hours(24),
            proforma_vat_percent: 0.0,
            search_stages: [2, 4, 8].map(Duration::from_secs).to_vec(),
        }
    }
}

impl Settings {
    pub async fn read() -> Self {
        let stored = retail_settings::all().await.unwrap_or_else(|error| {
            tracing::warn!(%error, "the retail settings cannot be read, the defaults count");
            HashMap::new()
        });
        Self::parse(&stored)
    }

    fn parse(stored: &HashMap<String, String>) -> Self {
        let default = Self::default();
        Self {
            default_markup_percent: setting(stored, MARKUP, percent).unwrap_or(default.default_markup_percent),
            cancel_buffer: setting(stored, BUFFER, hours).unwrap_or(default.cancel_buffer),
            proforma_vat_percent: setting(stored, VAT, percent).unwrap_or(default.proforma_vat_percent),
            search_stages: setting(stored, STAGES, stages).unwrap_or(default.search_stages),
        }
    }

    /// The most time any supplier gets.
    pub fn longest_stage(&self) -> Duration {
        self.search_stages.last().copied().unwrap_or_default()
    }
}

/// The settings as an operator sees them.
#[derive(Debug, Serialize)]
pub struct SettingsPage {
    pub default_markup_percent: f64,
    pub cancel_buffer_hours: i64,
    pub search_stage_timeouts_ms: Vec<u128>,
    pub proforma_vat_percent: f64,
    /// Those whose stored text makes no sense, so that the default counts.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub invalid: Vec<&'static str>,
}

/// What is missing stays as it is.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct SettingsChange {
    pub default_markup_percent: Option<f64>,
    pub cancel_buffer_hours: Option<i64>,
    pub search_stage_timeouts_ms: Option<Vec<i64>>,
    pub proforma_vat_percent: Option<f64>,
}

impl SettingsChange {
    /// The texts to store. They are read the way every search will read them, so whatever is taken here counts there.
    fn texts(&self) -> Result<Vec<(&'static str, String)>> {
        let mut texts = Vec::new();
        let mut take = |key, text: Option<String>, is_good: fn(&str) -> bool, message: &str| {
            match text {
                Some(text) if is_good(&text) => texts.push((key, text)),
                Some(_) => return Err(refused(ApiError::invalid(message))),
                None => {}
            }
            Ok(())
        };
        take(
            MARKUP,
            self.default_markup_percent.map(|percent| percent.to_string()),
            |text| percent(text).is_some(),
            "default_markup_percent must be a number between 0 and 100",
        )?;
        take(
            BUFFER,
            self.cancel_buffer_hours.map(|hours| hours.to_string()),
            |text| hours(text).is_some(),
            "cancel_buffer_hours must be a whole number between 0 and 336",
        )?;
        take(
            VAT,
            self.proforma_vat_percent.map(|percent| percent.to_string()),
            |text| percent(text).is_some(),
            "proforma_vat_percent must be a number between 0 and 100",
        )?;
        let stages_text = self.search_stage_timeouts_ms.as_ref().map(|stages| {
            let stages: Vec<String> = stages.iter().map(i64::to_string).collect();
            stages.join(",")
        });
        take(
            STAGES,
            stages_text,
            |text| stages(text).is_some(),
            "search_stage_timeouts_ms needs 1 to 5 values of 1000 to 30000 ms, each more than the one before it",
        )?;
        Ok(texts)
    }
}

/// The settings are the same for every organization: there is one retail site.
impl OperatorDesk<'_> {
    pub async fn settings(&self) -> Result<SettingsPage> {
        let stored = retail_settings::all().await?;
        let settings = Settings::parse(&stored);
        let makes_sense = |key| {
            stored.get(key).is_none_or(|text| match key {
                BUFFER => hours(text).is_some(),
                STAGES => stages(text).is_some(),
                _ => percent(text).is_some(),
            })
        };
        Ok(SettingsPage {
            default_markup_percent: settings.default_markup_percent,
            cancel_buffer_hours: settings.cancel_buffer.as_hours(),
            search_stage_timeouts_ms: settings.search_stages.iter().map(Duration::as_millis).collect(),
            proforma_vat_percent: settings.proforma_vat_percent,
            invalid: [MARKUP, BUFFER, VAT, STAGES]
                .into_iter()
                .filter(|key| !makes_sense(key))
                .collect(),
        })
    }

    pub async fn update_settings(&self, change: &SettingsChange) -> Result<SettingsPage> {
        let texts = change.texts()?;
        db::transaction(async |tx| {
            for (key, text) in &texts {
                retail_settings::write(tx, key, text, &self.operator.name).await?;
            }
            Ok(())
        })
        .await?;
        self.settings().await
    }
}

fn setting<T>(stored: &HashMap<String, String>, key: &str, read: fn(&str) -> Option<T>) -> Option<T> {
    let text = stored.get(key)?;
    let value = read(text);
    if value.is_none() {
        tracing::warn!(key, text, "a retail setting makes no sense, its default counts");
    }
    value
}

fn percent(text: &str) -> Option<f64> {
    number(text).filter(|percent| (0.0..=100.0).contains(percent))
}

fn hours(text: &str) -> Option<SignedDuration> {
    let hours = number(text).filter(|hours| (0..=MAX_CANCEL_BUFFER_HOURS).contains(hours))?;
    Some(SignedDuration::from_hours(hours))
}

/// Milliseconds with commas between them, each more than the one before it.
fn stages(text: &str) -> Option<Vec<Duration>> {
    let stages: Option<Vec<u64>> = text
        .split(',')
        .map(|stage| number(stage).filter(|ms| STAGE_MS.contains(ms)))
        .collect();
    let stages = stages.filter(|stages| stages.len() <= MAX_STAGES && stages.is_sorted_by(|a, b| a < b))?;
    Some(stages.into_iter().map(Duration::from_millis).collect())
}

fn number<T: FromStr>(text: &str) -> Option<T> {
    text.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse<const N: usize>(stored: [(&str, &str); N]) -> Settings {
        Settings::parse(&stored.map(|(key, value)| (key.to_owned(), value.to_owned())).into())
    }

    #[test]
    fn a_setting_that_makes_no_sense_keeps_its_default() {
        let stored = [
            ("default_markup_percent", " 7.5 "),
            ("cancel_buffer_hours", "0"),
            ("proforma_vat_percent", "15"),
            ("search_stage_timeouts_ms", "1000, 30000"),
        ];
        let wanted = Settings {
            default_markup_percent: 7.5,
            cancel_buffer: SignedDuration::ZERO,
            proforma_vat_percent: 15.0,
            search_stages: vec![Duration::from_secs(1), Duration::from_secs(30)],
        };
        assert_eq!(parse(stored), wanted);
        assert_eq!(parse(stored).longest_stage(), Duration::from_secs(30));

        for (key, values) in [
            ("default_markup_percent", &["", "-1", "100.1", "NaN", "5%"][..]),
            ("cancel_buffer_hours", &["-1", "337", "1.5"]),
            (
                "search_stage_timeouts_ms",
                &[
                    "",
                    "999",
                    "30001",
                    "2000,2000",
                    "4000,2000",
                    "1000,2000,3000,4000,5000,6000",
                ],
            ),
        ] {
            for value in values {
                assert_eq!(parse([(key, value)]), Settings::default(), "{key} {value}");
            }
        }
    }
}
