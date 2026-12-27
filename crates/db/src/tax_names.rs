//! Which of our tax types a supplier's tax or fee is, the names nobody has mapped yet, and the text a supplier wants beside
//! its taxes.
//!
//! Supplier codes and names are kept trimmed and in lower case. Whoever writes or looks for one brings it in that form.

use jiff::Timestamp;
use laravel::Result;
use laravel::db;
use serde::Serialize;

/// How many unmapped names a list has. They come from the suppliers, so their number has no limit of its own.
const MOST_UNMAPPED: i64 = 500;

/// A supplier's name of a tax, with our type and its category.
#[derive(Clone, Debug, PartialEq, Eq, db::FromRow)]
pub struct MappedName {
    pub supplier_code: String,
    pub name: String,
    pub tax_type: String,
    pub category: String,
    /// What a customer reads, in English and in Turkish.
    pub label_en: String,
    pub label_tr: String,
}

/// One of our own types.
#[derive(Debug, Serialize, db::FromRow)]
pub struct TaxType {
    pub code: String,
    pub category: String,
    pub label_en: String,
    pub label_tr: String,
    /// How many names of suppliers it stands for.
    pub mapped: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub updated_by: String,
    pub updated_at: Timestamp,
}

#[derive(Debug, Serialize, db::FromRow)]
pub struct Mapping {
    pub supplier_code: String,
    pub name: String,
    pub tax_type: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub updated_by: String,
    pub updated_at: Timestamp,
}

#[derive(Debug, Serialize, db::FromRow)]
pub struct Notice {
    pub supplier_code: String,
    /// The code of the legal text.
    pub notice: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub updated_by: String,
    pub updated_at: Timestamp,
}

#[derive(Debug, Serialize, db::FromRow)]
pub struct UnmappedName {
    pub supplier_code: String,
    pub name: String,
    pub first_seen_at: Timestamp,
    pub last_seen_at: Timestamp,
    pub seen_count: i64,
}

pub async fn mapped() -> Result<Vec<MappedName>> {
    db::query!(
        "SELECT m.supplier_code, m.name, m.tax_type, t.category, t.label_en, t.label_tr
         FROM own_portal.tax_name_mappings m JOIN own_portal.tax_types t ON t.code = m.tax_type
         ORDER BY m.supplier_code, m.name"
    )
    .select_as()
    .await
}

pub async fn types() -> Result<Vec<TaxType>> {
    db::query!(
        "SELECT t.code, t.category, t.label_en, t.label_tr, t.updated_by, t.updated_at,
             (SELECT count(*) FROM own_portal.tax_name_mappings m WHERE m.tax_type = t.code) AS mapped
         FROM own_portal.tax_types t ORDER BY t.code"
    )
    .select_as()
    .await
}

pub async fn mappings() -> Result<Vec<Mapping>> {
    db::query!(
        "SELECT supplier_code, name, tax_type, updated_by, updated_at
         FROM own_portal.tax_name_mappings ORDER BY supplier_code, name"
    )
    .select_as()
    .await
}

pub async fn notices() -> Result<Vec<Notice>> {
    db::query!(
        "SELECT supplier_code, notice, updated_by, updated_at
         FROM own_portal.tax_supplier_notices ORDER BY supplier_code"
    )
    .select_as()
    .await
}

/// The names that came without a mapping and still have none, the last seen first.
pub async fn unmapped() -> Result<Vec<UnmappedName>> {
    let limit = MOST_UNMAPPED;
    db::query!(
        "SELECT u.supplier_code, u.name, u.first_seen_at, u.last_seen_at, u.seen_count
         FROM own_portal.tax_unmapped u
         WHERE NOT EXISTS (SELECT 1 FROM own_portal.tax_name_mappings m
                           WHERE m.supplier_code = u.supplier_code AND m.name = u.name)
         ORDER BY u.last_seen_at DESC, u.supplier_code, u.name LIMIT {limit}"
    )
    .select_as()
    .await
}

/// Makes a type, or changes one with this code. The code itself never changes, because partners hold it.
pub async fn save_type(code: &str, category: &str, label_en: &str, label_tr: &str, by: &str) -> Result<TaxType> {
    let saved = db::query!(
        "INSERT INTO own_portal.tax_types AS t (code, category, label_en, label_tr, updated_by)
         VALUES ({code}, {category}, {label_en}, {label_tr}, {by})
         ON CONFLICT (code) DO UPDATE
            SET category = excluded.category, label_en = excluded.label_en, label_tr = excluded.label_tr,
                updated_by = excluded.updated_by, updated_at = now()
         RETURNING t.code, t.category, t.label_en, t.label_tr, t.updated_by, t.updated_at,
             (SELECT count(*) FROM own_portal.tax_name_mappings m WHERE m.tax_type = t.code) AS mapped"
    );
    let saved: Option<TaxType> = saved.select_one_as().await?;
    Ok(saved.expect("INSERT … RETURNING answers with its row"))
}

/// `false` when there is no such type. It breaks a foreign key while a name is mapped to it.
pub async fn delete_type(code: &str) -> Result<bool> {
    let deleted = db::query!("DELETE FROM own_portal.tax_types WHERE code = {code}")
        .delete()
        .await?;
    Ok(deleted > 0)
}

/// Says which type a name is, also when it had another one. It breaks a foreign key when there is no such type.
pub async fn map(supplier_code: &str, name: &str, tax_type: &str, by: &str) -> Result<Mapping> {
    let saved = db::query!(
        "INSERT INTO own_portal.tax_name_mappings (supplier_code, name, tax_type, updated_by)
         VALUES ({supplier_code}, {name}, {tax_type}, {by})
         ON CONFLICT (supplier_code, name) DO UPDATE
            SET tax_type = excluded.tax_type, updated_by = excluded.updated_by, updated_at = now()
         RETURNING supplier_code, name, tax_type, updated_by, updated_at"
    );
    let saved: Option<Mapping> = saved.select_one_as().await?;
    Ok(saved.expect("INSERT … RETURNING answers with its row"))
}

pub async fn unmap(supplier_code: &str, name: &str) -> Result<bool> {
    let deleted =
        db::query!("DELETE FROM own_portal.tax_name_mappings WHERE supplier_code = {supplier_code} AND name = {name}");
    Ok(deleted.delete().await? > 0)
}

/// An empty `notice` takes the text away.
pub async fn set_notice(supplier_code: &str, notice: &str, by: &str) -> Result<()> {
    if notice.is_empty() {
        db::query!("DELETE FROM own_portal.tax_supplier_notices WHERE supplier_code = {supplier_code}")
            .delete()
            .await?;
        return Ok(());
    }
    db::query!(
        "INSERT INTO own_portal.tax_supplier_notices (supplier_code, notice, updated_by)
         VALUES ({supplier_code}, {notice}, {by})
         ON CONFLICT (supplier_code) DO UPDATE
            SET notice = excluded.notice, updated_by = excluded.updated_by, updated_at = now()"
    )
    .statement()
    .await?;
    Ok(())
}

/// Puts a name on the list from which an operator maps names, or counts it once more.
pub async fn record_unmapped(supplier_code: &str, name: &str) -> Result<()> {
    db::query!(
        "INSERT INTO own_portal.tax_unmapped (supplier_code, name)
         VALUES (lower(btrim({supplier_code})), lower(btrim({name})))
         ON CONFLICT (supplier_code, name) DO UPDATE
            SET last_seen_at = now(), seen_count = tax_unmapped.seen_count + 1"
    )
    .statement()
    .await?;
    Ok(())
}

/// Takes a name from that list. It comes back when a supplier sends it again.
pub async fn forget_unmapped(supplier_code: &str, name: &str) -> Result<bool> {
    let deleted =
        db::query!("DELETE FROM own_portal.tax_unmapped WHERE supplier_code = {supplier_code} AND name = {name}");
    Ok(deleted.delete().await? > 0)
}
