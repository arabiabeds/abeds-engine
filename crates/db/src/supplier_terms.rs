//! `own_portal.supplier_commercial_terms`: how and when we pay a supplier. A supplier has one row or none.

use jiff::Timestamp;
use laravel::Result;
use laravel::db;
use serde::{Deserialize, Serialize};

/// The terms as somebody fills them in.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Terms {
    pub payment_type: String,
    pub payment_period: String,
    pub invoice_period: String,
    pub currency: String,
    /// `None` for credit without an end.
    pub credit_limit: Option<f64>,
    pub custom_period_explanation: String,
    pub internal_note: String,
}

#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct StoredTerms {
    pub supplier_id: i64,
    pub payment_type: String,
    pub payment_period: String,
    pub invoice_period: String,
    pub currency: String,
    pub credit_limit: Option<f64>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub custom_period_explanation: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub internal_note: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

macro_rules! columns {
    () => {
        "supplier_id, payment_type, payment_period, invoice_period, currency::text AS currency,
         credit_limit::float8 AS credit_limit, coalesce(custom_period_explanation, '') AS custom_period_explanation,
         coalesce(internal_note, '') AS internal_note, created_at, updated_at"
    };
}

pub async fn find(supplier_id: i64) -> Result<Option<StoredTerms>> {
    let terms = db::default_connection()?.query(concat!(
        "SELECT ",
        columns!(),
        " FROM own_portal.supplier_commercial_terms WHERE supplier_id = $1"
    ));
    terms.bind(supplier_id).select_one_as().await
}

/// Replaces the terms of a supplier. `None` when it is not one of the organization.
pub async fn save(organization_id: i64, supplier_id: i64, terms: &Terms) -> Result<Option<StoredTerms>> {
    let saved = db::default_connection()?.query(concat!(
        "INSERT INTO own_portal.supplier_commercial_terms (supplier_id, payment_type, payment_period, invoice_period,
             currency, credit_limit, custom_period_explanation, internal_note)
         SELECT id, $3, $4, $5, $6, $7::float8::numeric, nullif($8, ''), nullif($9, '')
         FROM own_portal.suppliers WHERE id = $1 AND organization_id = $2
         ON CONFLICT (supplier_id) DO UPDATE SET
             payment_type = excluded.payment_type, payment_period = excluded.payment_period,
             invoice_period = excluded.invoice_period, currency = excluded.currency,
             credit_limit = excluded.credit_limit, custom_period_explanation = excluded.custom_period_explanation,
             internal_note = excluded.internal_note, updated_at = now()
         RETURNING ",
        columns!()
    ));
    let saved = saved.bind(supplier_id).bind(organization_id);
    let saved = saved
        .bind(&terms.payment_type)
        .bind(&terms.payment_period)
        .bind(&terms.invoice_period);
    let saved = saved.bind(&terms.currency).bind(terms.credit_limit);
    let saved = saved.bind(&terms.custom_period_explanation).bind(&terms.internal_note);
    saved.select_one_as().await
}
