//! `own_portal.organizations` and the modules each one has.
//!
//! An organization is the data scope of every signed-in caller but the platform owner. Nothing here
//! falls back to a default one.

use std::collections::HashMap;

use laravel::Result;
use laravel::db;
use serde::Serialize;

#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Organization {
    pub id: i64,
    pub slug: String,
    pub name: String,
    pub active: bool,
    pub default_currency: String,
}

/// Every organization, by its slug.
pub async fn all() -> Result<Vec<Organization>> {
    db::query!(
        "SELECT id, slug_normalized AS slug, name, active, default_currency FROM own_portal.organizations
         ORDER BY slug_normalized"
    )
    .select_as()
    .await
}

pub async fn find(id: i64) -> Result<Option<Organization>> {
    db::query!(
        "SELECT id, slug_normalized AS slug, name, active, default_currency FROM own_portal.organizations
         WHERE id = {id}"
    )
    .select_one_as()
    .await
}

/// Notes that somebody who belongs to no organization went to work in one, or left it.
pub async fn note_visit(organization_id: i64, username: &str, has_come: bool) -> Result<()> {
    let event = if has_come {
        "organization_context_selected"
    } else {
        "organization_context_cleared"
    };
    db::query!(
        "INSERT INTO own_portal.organization_audit_events (actor_id, event_name, organization_id)
         VALUES ({username}, {event}, {organization_id})"
    )
    .insert()
    .await?;
    Ok(())
}

/// Every organization's id by its lower-case slug. Lower a slug before looking it up.
pub async fn ids_by_slug() -> Result<HashMap<String, i64>> {
    #[derive(db::FromRow)]
    struct Row {
        slug: String,
        id: i64,
    }

    let rows = db::query!("SELECT slug_normalized AS slug, id FROM own_portal.organizations")
        .select_as::<Row>()
        .await?;
    Ok(rows.into_iter().map(|row| (row.slug, row.id)).collect())
}

/// What a search without a currency is priced in, or `None` when there is no such organization.
pub async fn default_currency(organization_id: i64) -> Result<Option<String>> {
    db::query!("SELECT default_currency FROM own_portal.organizations WHERE id = {organization_id}")
        .scalar::<String>()
        .await
}

/// Says whether there is such an organization.
pub async fn set_default_currency(organization_id: i64, currency: &str) -> Result<bool> {
    let updated =
        db::query!("UPDATE own_portal.organizations SET default_currency = {currency} WHERE id = {organization_id}");
    Ok(updated.update().await? > 0)
}

/// Whether the organization has a module, or `None` when there is no such organization. The two are
/// kept apart so that an unknown organization is never read as one that lacks a module.
pub async fn has_module(organization_id: i64, module: &str) -> Result<Option<bool>> {
    db::query!(
        "SELECT EXISTS (SELECT 1 FROM own_portal.organization_modules
                        WHERE organization_id = {organization_id} AND module = {module})
         FROM own_portal.organizations
         WHERE id = {organization_id}"
    )
    .scalar::<bool>()
    .await
}
