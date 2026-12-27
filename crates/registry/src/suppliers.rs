//! Who the suppliers are, what they can do, and how we pay them.

use std::collections::BTreeMap;

use abeds_auth::internal::Operator;
use abeds_db::supplier_profiles::{self, Adapter, Profile};
use abeds_db::supplier_terms::{self, StoredTerms, Terms};
use abeds_db::suppliers::{self, Capability, Change, Entry};
use abeds_db::{Error, Result};
use abeds_foundation::error::ApiError;
use laravel::db;
use serde::{Deserialize, Serialize};

use crate::{Registry, invalid, no_such, refused, require_organization};

const STATUSES: [&str; 2] = ["active", "inactive"];
const PAYMENT_TYPES: [&str; 6] = [
    "bank_transfer",
    "credit_card",
    "virtual_card",
    "direct_debit",
    "prepaid",
    "postpaid",
];
const PERIODS: [&str; 5] = ["daily", "weekly", "biweekly", "monthly", CUSTOM];
/// A period that only its explanation describes.
const CUSTOM: &str = "custom";
const MAX_NAME: usize = 200;
/// The column takes sixteen digits before the point.
const MOST_CREDIT: f64 = 1e16;

/// A supplier as it is filled in. A change leaves alone what is missing or empty.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct SupplierForm {
    pub name: String,
    pub code: String,
    /// A new supplier is always active.
    pub status: String,
    pub priority: Option<i64>,
}

/// A supplier with everything about it but its credentials.
#[derive(Debug, Serialize)]
pub struct SupplierDetail {
    #[serde(flatten)]
    supplier: Entry,
    #[serde(skip_serializing_if = "Option::is_none")]
    commercial_terms: Option<StoredTerms>,
    profiles: Vec<Profile>,
    /// What we booked there and did not cancel. Our payments are not kept here, so nothing ever lowers it.
    credit_used_usd: f64,
    /// Only shown to people: no booking is refused over it. Missing without a limit, and when there is no rate for its
    /// currency.
    #[serde(skip_serializing_if = "Option::is_none")]
    credit_available_usd: Option<f64>,
}

impl Registry {
    /// The protocols a supplier can be reached over.
    pub async fn adapters(&self) -> Result<Vec<Adapter>> {
        supplier_profiles::adapters().await
    }

    pub async fn suppliers(&self, operator: &Operator) -> Result<Vec<Entry>> {
        suppliers::of_organization(operator.organization_id).await
    }

    pub async fn supplier(&self, operator: &Operator, id: i64) -> Result<SupplierDetail> {
        let supplier = find(operator, id).await?;
        let commercial_terms = supplier_terms::find(id).await?;
        let credit_used_usd = suppliers::booked_usd(&supplier.code).await?;
        let limit_usd = commercial_terms.as_ref().and_then(|terms| {
            let rates = &self.search.setup().fx;
            rates.convert(terms.credit_limit?, &terms.currency, "USD")
        });
        Ok(SupplierDetail {
            profiles: supplier_profiles::of_supplier(id).await?,
            supplier,
            commercial_terms,
            credit_used_usd,
            credit_available_usd: limit_usd.map(|limit| limit - credit_used_usd),
        })
    }

    pub async fn create(&self, operator: &Operator, form: SupplierForm) -> Result<Entry> {
        require_organization(operator, "creating a supplier")?;
        let name = form.name.trim();
        if name.is_empty() {
            return Err(invalid("name", "name is required"));
        }
        if name.len() > MAX_NAME {
            return Err(invalid("name", format!("name is at most {MAX_NAME} characters")));
        }
        let code = check_code(&form.code)?;
        let priority = check_priority(form.priority)?;
        let created = suppliers::create(operator.organization_id, name, code, priority).await;
        let created =
            created.map_err(|error| taken(error, format!("a supplier named {name} (or that code) already exists")));
        created?.ok_or_else(|| Error::msg("the new supplier was not returned"))
    }

    pub async fn update(&self, operator: &Operator, id: i64, form: SupplierForm) -> Result<Entry> {
        let status = form.status.trim().to_lowercase();
        if !status.is_empty() && !STATUSES.contains(&&*status) {
            return Err(invalid("status", "status must be active or inactive"));
        }
        let filled = |text: &str| Some(text.trim().to_owned()).filter(|text| !text.is_empty());
        let change = Change {
            name: filled(&form.name),
            code: check_code(&form.code)?.map(str::to_owned),
            status: filled(&status),
            priority: check_priority(form.priority)?,
        };
        let updated = suppliers::update(operator.organization_id, id, &change).await;
        let updated = updated.map_err(|error| taken(error, "another supplier already uses that name or code"));
        updated?.ok_or_else(|| no_such("supplier"))
    }

    /// Switches capabilities on or off. One that is not named stays as it is.
    pub async fn set_capabilities(
        &self,
        operator: &Operator,
        id: i64,
        capabilities: &BTreeMap<String, bool>,
    ) -> Result<Entry> {
        let unknown: Vec<&str> = capabilities
            .keys()
            .map(String::as_str)
            .filter(|key| !Capability::KEYS.contains(key))
            .collect();
        if !unknown.is_empty() {
            let message = format!("unknown capability key(s): {}", unknown.join(", "));
            return Err(invalid("capabilities", message));
        }
        let updated = suppliers::set_capabilities(operator.organization_id, id, capabilities).await?;
        updated.ok_or_else(|| no_such("supplier"))
    }

    /// Deletes a supplier that nothing belongs to. One we ever booked with is made inactive instead.
    pub async fn delete(&self, operator: &Operator, id: i64) -> Result<()> {
        match suppliers::delete(operator.organization_id, id).await {
            Ok(true) => Ok(()),
            Ok(false) => Err(no_such("supplier")),
            Err(error) if db::is_foreign_key_violation(&error) => Err(still_needed(id).await?),
            Err(error) => Err(error),
        }
    }

    pub async fn save_terms(&self, operator: &Operator, id: i64, terms: Terms) -> Result<StoredTerms> {
        let trimmed = |text: String| text.trim().to_owned();
        let terms = Terms {
            payment_type: trimmed(terms.payment_type),
            payment_period: trimmed(terms.payment_period),
            invoice_period: trimmed(terms.invoice_period),
            currency: trimmed(terms.currency),
            custom_period_explanation: trimmed(terms.custom_period_explanation),
            ..terms
        };
        // A supplier that is not there comes first, as everywhere else.
        find(operator, id).await?;
        if !are_valid(&terms) {
            return Err(invalid("commercial_terms", "invalid supplier commercial terms"));
        }
        let saved = supplier_terms::save(operator.organization_id, id, &terms).await?;
        saved.ok_or_else(|| no_such("supplier"))
    }
}

pub(crate) async fn find(operator: &Operator, id: i64) -> Result<Entry> {
    let supplier = suppliers::find(operator.organization_id, id).await?;
    supplier.ok_or_else(|| no_such("supplier"))
}

fn are_valid(terms: &Terms) -> bool {
    let periods = [&*terms.payment_period, &*terms.invoice_period];
    let is_explained = !periods.contains(&CUSTOM) || !terms.custom_period_explanation.is_empty();
    let is_currency = terms.currency.len() == 3 && terms.currency.bytes().all(|byte| byte.is_ascii_uppercase());
    let is_limit = terms
        .credit_limit
        .is_none_or(|limit| (0.0..MOST_CREDIT).contains(&limit));
    let are_known =
        PAYMENT_TYPES.contains(&&*terms.payment_type) && periods.iter().all(|period| PERIODS.contains(period));
    are_known && is_explained && is_currency && is_limit
}

/// `None` for a supplier without a code.
fn check_code(code: &str) -> Result<Option<&str>> {
    let code = code.trim();
    let is_valid = matches!(code.len(), 2..=32)
        && code.starts_with(|first: char| first.is_ascii_lowercase())
        && code
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_');
    match code {
        "" => Ok(None),
        code if is_valid => Ok(Some(code)),
        _ => Err(invalid(
            "code",
            "invalid supplier code: must match ^[a-z][a-z0-9_]{1,31}$",
        )),
    }
}

fn check_priority(priority: Option<i64>) -> Result<Option<i32>> {
    match priority {
        Some(priority) => match i32::try_from(priority) {
            Ok(priority @ 1..=1000) => Ok(Some(priority)),
            _ => Err(invalid(
                "priority",
                "invalid supplier priority: must be between 1 and 1000",
            )),
        },
        None => Ok(None),
    }
}

fn taken(error: Error, message: impl Into<String>) -> Error {
    if db::is_unique_violation(&error) {
        refused(ApiError::invalid(message))
    } else {
        error
    }
}

/// Says what belongs to a supplier that cannot be deleted.
async fn still_needed(id: i64) -> Result<Error> {
    let kept = suppliers::references(id).await?;
    let list: Vec<String> = kept
        .iter()
        .map(|kept| format!("{} ({})", kept.table_name, kept.count))
        .collect();
    let by = match list.is_empty() {
        // Whatever stopped it is gone since.
        true => "other rows".to_owned(),
        false => list.join(", "),
    };
    let counts: BTreeMap<&str, i64> = kept.iter().map(|kept| (&*kept.table_name, kept.count)).collect();
    let error = ApiError::conflict(format!("supplier {id} is still referenced by {by}"));
    let error = error.with_detail("entity", &"supplier").with_detail("id", &id);
    Ok(refused(error.with_detail("referenced_by", &counts)))
}
