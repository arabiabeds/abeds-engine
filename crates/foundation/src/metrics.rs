//! What this process has done since it started, counted for whoever watches it.
//!
//! The counts are in one place for the whole process, because what is counted happens everywhere: at the gateway, in a
//! search, on a page. Names and borders are the Go service's, so that both services fit into one picture. The labels are
//! only ever a route, a supplier or a stage, never what somebody sent: each new one is kept until the process ends.

use std::collections::BTreeMap;
use std::fmt::{Display, Write as _};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// The upper borders of the buckets in milliseconds. With other ones a histogram could not be compared with its own past.
const BORDERS: [f64; 10] = [5.0, 10.0, 25.0, 50.0, 100.0, 250.0, 500.0, 1000.0, 2500.0, 5000.0];

static COUNTED: LazyLock<Mutex<Counted>> = LazyLock::new(Mutex::default);

#[derive(Default)]
struct Counted {
    requests: BTreeMap<(String, u16), Histogram>,
    suppliers: BTreeMap<String, Histogram>,
    supplier_errors: BTreeMap<String, u64>,
    stages: BTreeMap<&'static str, Histogram>,
}

#[derive(Default)]
struct Histogram {
    /// How many fell below each border and above the one before it.
    buckets: [u64; BORDERS.len()],
    count: u64,
    sum: f64,
}

impl Histogram {
    fn add(&mut self, took: Duration) {
        let milliseconds = took.as_secs_f64() * 1000.0;
        if let Some(bucket) = BORDERS.iter().position(|border| milliseconds <= *border) {
            self.buckets[bucket] += 1;
        }
        self.count += 1;
        self.sum += milliseconds;
    }
}

/// Counts an answered request. `route` is the pattern of the address and never the address itself. A stream counts until
/// it begins.
pub fn request(route: &str, status: u16, took: Duration) {
    let mut counted = counted();
    let key = (route.to_owned(), status);
    counted.requests.entry(key).or_default().add(took);
}

/// Counts a call of a search to a supplier.
pub fn supplier_call(supplier: &str, took: Duration, has_failed: bool) {
    let mut counted = counted();
    counted.suppliers.entry(supplier.to_owned()).or_default().add(took);
    if has_failed {
        *counted.supplier_errors.entry(supplier.to_owned()).or_default() += 1;
    }
}

/// Counts what a search spent on one of its stages.
pub fn search_stage(stage: &'static str, took: Duration) {
    counted().stages.entry(stage).or_default().add(took);
}

fn counted() -> MutexGuard<'static, Counted> {
    COUNTED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A number that nobody counts here, as it is at this moment.
#[derive(Clone, Copy, Debug)]
pub struct Reading {
    pub name: &'static str,
    pub help: &'static str,
    /// `counter` for one that only grows, and `gauge` for any other.
    pub kind: &'static str,
    pub value: u64,
}

/// Everything in the text format of Prometheus.
#[must_use]
pub fn text(readings: &[Reading]) -> String {
    let mut text = String::new();
    let counted = counted();
    histograms(
        &mut text,
        "abeds_http_request_duration_ms",
        "How long an answer took.",
        counted.requests.iter().map(|((route, status), took)| {
            let labels = format!("{},{}", label("route", route), label("status", &status.to_string()));
            (labels, took)
        }),
    );
    histograms(
        &mut text,
        "abeds_supplier_request_duration_ms",
        "How long a supplier took to answer a search.",
        counted
            .suppliers
            .iter()
            .map(|(code, took)| (label("supplier", code), took)),
    );
    let name = "abeds_supplier_errors_total";
    head(
        &mut text,
        name,
        "Calls of a search to a supplier that failed.",
        "counter",
    );
    for (code, errors) in &counted.supplier_errors {
        line(&mut text, name, &label("supplier", code), errors);
    }
    histograms(
        &mut text,
        "abeds_search_stage_duration_ms",
        "What a search spent on each of its stages.",
        counted.stages.iter().map(|(stage, took)| (label("stage", stage), took)),
    );
    for reading in readings {
        head(&mut text, reading.name, reading.help, reading.kind);
        line(&mut text, reading.name, "", &reading.value);
    }
    text
}

fn histograms<'a>(text: &mut String, name: &str, help: &str, series: impl Iterator<Item = (String, &'a Histogram)>) {
    head(text, name, help, "histogram");
    for (labels, histogram) in series {
        let mut below = 0;
        for (border, count) in BORDERS.iter().zip(histogram.buckets) {
            below += count;
            let labels = format!("{labels},{}", label("le", &border.to_string()));
            line(text, &format!("{name}_bucket"), &labels, &below);
        }
        let labels_of_all = format!("{labels},{}", label("le", "+Inf"));
        line(text, &format!("{name}_bucket"), &labels_of_all, &histogram.count);
        line(text, &format!("{name}_sum"), &labels, &histogram.sum);
        line(text, &format!("{name}_count"), &labels, &histogram.count);
    }
}

fn head(text: &mut String, name: &str, help: &str, kind: &str) {
    writeln!(text, "# HELP {name} {help}\n# TYPE {name} {kind}").expect("a String takes every write");
}

fn line(text: &mut String, name: &str, labels: &str, value: &impl Display) {
    let labels = if labels.is_empty() {
        String::new()
    } else {
        format!("{{{labels}}}")
    };
    writeln!(text, "{name}{labels} {value}").expect("a String takes every write");
}

fn label(name: &str, value: &str) -> String {
    let value = value.replace('\\', r"\\").replace('"', "\\\"").replace('\n', r"\n");
    format!("{name}=\"{value}\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_counted_can_be_read() {
        supplier_call("made \"up\"", Duration::from_micros(4_500), false);
        supplier_call("made \"up\"", Duration::from_millis(100), true);
        supplier_call("made \"up\"", Duration::from_secs(9), true);
        request("GET /made/{up}", 404, Duration::from_millis(7));
        let text = text(&[Reading {
            name: "abeds_made_up",
            help: "Nothing.",
            kind: "gauge",
            value: 3,
        }]);

        let supplier = r#"abeds_supplier_request_duration_ms_bucket{supplier="made \"up\"",le="#;
        for (border, below) in [("5", 1), ("50", 1), ("100", 2), ("5000", 2), ("+Inf", 3)] {
            let line = format!("{supplier}\"{border}\"}} {below}\n");
            assert!(text.contains(&line), "{line} is not in {text}");
        }
        for line in [
            r#"abeds_supplier_request_duration_ms_sum{supplier="made \"up\""} 9104.5"#,
            r#"abeds_supplier_request_duration_ms_count{supplier="made \"up\""} 3"#,
            r#"abeds_supplier_errors_total{supplier="made \"up\""} 2"#,
            r#"abeds_http_request_duration_ms_bucket{route="GET /made/{up}",status="404",le="5"} 0"#,
            r#"abeds_http_request_duration_ms_bucket{route="GET /made/{up}",status="404",le="10"} 1"#,
            "# HELP abeds_made_up Nothing.\n# TYPE abeds_made_up gauge\nabeds_made_up 3",
        ] {
            assert!(text.contains(&format!("{line}\n")), "{line} is not in {text}");
        }
    }
}
