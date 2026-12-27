//! When and how guests arrive and leave, as the supplier states it.
//!
//! The times are in our own columns, the rest only in the supplier's document.

use abeds_foundation::decode::decode;
use abeds_foundation::json::Any;
use serde::Deserialize;
use serde_json::Value;

use crate::html;
use crate::types::{CheckinTerms, CheckoutTerms, PropertySummary};

/// The times and instructions of a property. Whatever its document does not state, or states in a shape
/// we do not know, is left empty.
pub(crate) fn terms(property: &PropertySummary, document: &str) -> (CheckinTerms, CheckoutTerms) {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Document {
        checkin: Checkin,
        checkout: Checkout,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Checkin {
        instructions: Value,
        special_instructions: Value,
        min_age: Value,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Checkout {
        instructions: Value,
    }

    // One part of another shape says nothing about the other.
    let document: Document = decode(document.as_bytes()).unwrap_or_else(|unreadable| unreadable.partial);
    let lines = |text: &Value| text.as_str().map(html::lines).unwrap_or_default();
    let min_age = document.checkin.min_age.as_f64();
    let checkin = CheckinTerms {
        begin_time: property.checkin_begin.clone(),
        end_time: property.checkin_end.clone(),
        min_age: min_age
            .filter(|age| *age > 0.0 && age.fract() == 0.0)
            .map(|age| age as i64),
        instructions: lines(&document.checkin.instructions),
        special_instructions: lines(&document.checkin.special_instructions),
    };
    let checkout = CheckoutTerms {
        time: property.checkout_time.clone(),
        instructions: lines(&document.checkout.instructions),
    };
    (checkin, checkout)
}

/// The check-in instructions as one text: the supplier's policy on it, or else its instructions.
///
/// Of a supplier other than Expedia we have never stored any. Its properties answer a sentence of ours,
/// because clients have come to show it.
pub(crate) fn instructions(property: &PropertySummary, policy: Option<&Any>, checkin: &CheckinTerms) -> String {
    if let Some(Any::String(policy)) = policy {
        let policy = html::lines(policy).join(" ");
        if !policy.is_empty() {
            return policy;
        }
    }
    // Only the ids of the other suppliers' properties name their supplier, as in `jp:123`.
    if !property.property_id.contains(':') {
        return checkin.instructions.join("\n");
    }
    let begin = Some(&*property.checkin_begin)
        .filter(|time| !time.is_empty())
        .unwrap_or("15:00");
    let end = match &*property.checkin_end {
        "" => String::new(),
        end => format!(" and ends at {end}"),
    };
    let checkout = match &*property.checkout_time {
        "" => String::new(),
        time => format!(" Check-out is by {time}."),
    };
    format!(
        "Check-in begins at {begin}{end}.{checkout} A government-issued photo ID and a credit card or cash deposit may \
         be required at check-in."
    )
}
