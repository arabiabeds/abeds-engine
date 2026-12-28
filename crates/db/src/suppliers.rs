//! `own_portal.suppliers`: who we buy from. How they are reached is in [`supplier_profiles`](crate::supplier_profiles).

use std::collections::BTreeMap;

use jiff::Timestamp;
use laravel::Result;
use laravel::db;
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, db::FromRow)]
pub struct Supplier {
    pub code: String,
    /// Whether a search asks it.
    pub active: bool,
    /// Decides between equal prices: the lower number wins.
    pub priority: i32,
}

/// Every supplier with a code. One without cannot be asked for anything.
pub async fn all() -> Result<Vec<Supplier>> {
    db::query!(
        "SELECT code, status = 'active' AS active, priority FROM own_portal.suppliers
         WHERE code IS NOT NULL AND code <> ''
         ORDER BY code"
    )
    .select_as()
    .await
}

/// Something not every supplier can do. An operator switches it on for a supplier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    PropertyNotifications,
    GuestEditing,
    PartialCancellation,
    HotelMessaging,
    WebhookSimulation,
    ConfirmationNumbers,
}

impl Capability {
    /// Every key an operator can switch. Those without a variant are only shown to clients.
    pub const KEYS: [&str; 9] = [
        "hotel_messaging",
        "property_notifications",
        "price_hold_quote",
        "cancel_penalty_quote",
        "webhook_telemetry",
        "webhook_simulation",
        "hcn_management",
        "guest_editing",
        "partial_cancellation",
    ];

    /// Its key in the column, which clients read too when it is missing.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PropertyNotifications => "property_notifications",
            Self::GuestEditing => "guest_editing",
            Self::PartialCancellation => "partial_cancellation",
            Self::HotelMessaging => "hotel_messaging",
            Self::WebhookSimulation => "webhook_simulation",
            Self::ConfirmationNumbers => "hcn_management",
        }
    }
}

/// Whether the supplier can do this. A supplier we do not know can do nothing, and neither can one whose
/// entry does not say so.
pub async fn is_capable(code: &str, capability: Capability) -> Result<bool> {
    let key = capability.as_str();
    let is_capable = db::query!(
        "SELECT coalesce(capabilities->{key} = 'true'::jsonb, FALSE) FROM own_portal.suppliers
         WHERE lower(code) = lower(btrim({code})) AND code <> ''"
    )
    .scalar::<bool>()
    .await?;
    Ok(is_capable == Some(true))
}

/// The suppliers with this code. Each organization can have one, so there may be several.
pub async fn ids_by_code(code: &str) -> Result<Vec<i64>> {
    let ids = db::query!("SELECT id FROM own_portal.suppliers WHERE code = {code} ORDER BY id");
    let ids: Vec<(i64,)> = ids.select_as().await?;
    Ok(ids.into_iter().map(|(id,)| id).collect())
}

/// The codes of the suppliers that sell at least one hotel of ours, also of those that are not searched.
pub async fn with_hotels() -> Result<Vec<String>> {
    db::query!(
        "SELECT s.code FROM own_portal.suppliers s
         WHERE s.code <> ''
           AND EXISTS (SELECT 1 FROM own_portal.properties p
                       JOIN own_portal.hotel_members m ON m.property_id = p.property_id
                       WHERE p.supplier_id = s.id)
         ORDER BY s.code"
    )
    .select_as()
    .await
}

/// A supplier as our own staff looks after it.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Entry {
    pub id: i64,
    pub organization_id: i64,
    pub name: String,
    /// What bookings, rules and drivers call it. Empty for one that cannot be searched yet.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub code: String,
    /// `active` or `inactive`.
    pub status: String,
    pub priority: i32,
    /// What it can do, by the key of a [`Capability`]. A missing key means no.
    #[db(json)]
    pub capabilities: BTreeMap<String, bool>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// What a change leaves alone is `None`.
#[derive(Clone, Debug, Default)]
pub struct Change {
    pub name: Option<String>,
    pub code: Option<String>,
    pub status: Option<String>,
    pub priority: Option<i32>,
}

// A macro, so that every statement answers with the same columns and stays a literal.
macro_rules! entry {
    ($($part:literal),+) => {
        concat!(
            $($part,)+
            " id, organization_id, name, coalesce(code, '') AS code, status, priority,
                 coalesce(capabilities, '{}') AS capabilities, created_at, updated_at"
        )
    };
}

/// The suppliers of an organization by name.
pub async fn of_organization(organization_id: i64) -> Result<Vec<Entry>> {
    let suppliers = db::default_connection()?.query(concat!(
        entry!("SELECT"),
        " FROM own_portal.suppliers WHERE organization_id = $1 ORDER BY lower(name), code"
    ));
    suppliers.bind(organization_id).select_as().await
}

pub async fn find(organization_id: i64, id: i64) -> Result<Option<Entry>> {
    let supplier = db::default_connection()?.query(concat!(
        entry!("SELECT"),
        " FROM own_portal.suppliers WHERE id = $1 AND organization_id = $2"
    ));
    supplier.bind(id).bind(organization_id).select_one_as().await
}

/// Fails with a [unique violation](db::is_unique_violation) when the name or the code is taken.
pub async fn create(
    organization_id: i64,
    name: &str,
    code: Option<&str>,
    priority: Option<i32>,
) -> Result<Option<Entry>> {
    let created = db::default_connection()?.query(entry!(
        "INSERT INTO own_portal.suppliers (organization_id, name, code, priority)
         VALUES ($1, $2, $3, coalesce($4::int, 100))
         RETURNING"
    ));
    let created = created.bind(organization_id).bind(name).bind(code).bind(priority);
    created.select_one_as().await
}

/// `None` when the organization has no such supplier. Fails as [`create`] does.
pub async fn update(organization_id: i64, id: i64, change: &Change) -> Result<Option<Entry>> {
    let updated = db::default_connection()?.query(entry!(
        "UPDATE own_portal.suppliers
            SET name = coalesce($3, name), code = coalesce($4, code), status = coalesce($5, status),
                priority = coalesce($6::int, priority), updated_at = now()
          WHERE id = $1 AND organization_id = $2
         RETURNING"
    ));
    let updated = updated.bind(id).bind(organization_id);
    let updated = updated.bind(change.name.as_deref()).bind(change.code.as_deref());
    let updated = updated.bind(change.status.as_deref()).bind(change.priority);
    updated.select_one_as().await
}

/// Switches the named capabilities on or off and leaves the others as they are.
pub async fn set_capabilities(
    organization_id: i64,
    id: i64,
    capabilities: &BTreeMap<String, bool>,
) -> Result<Option<Entry>> {
    let updated = db::default_connection()?.query(entry!(
        "UPDATE own_portal.suppliers
            SET capabilities = coalesce(capabilities, '{}') || $3::jsonb, updated_at = now()
          WHERE id = $1 AND organization_id = $2
         RETURNING"
    ));
    let capabilities = serde_json::to_string(capabilities)?;
    let updated = updated.bind(id).bind(organization_id).bind(capabilities);
    updated.select_one_as().await
}

/// Says whether there was such a supplier. Fails with a [foreign key violation](db::is_foreign_key_violation) when
/// something still belongs to it; [`references`] says what.
pub async fn delete(organization_id: i64, id: i64) -> Result<bool> {
    let deleted =
        db::query!("DELETE FROM own_portal.suppliers WHERE id = {id} AND organization_id = {organization_id}");
    Ok(deleted.delete().await? > 0)
}

/// How many rows of a table belong to a supplier.
#[derive(Clone, Debug, db::FromRow)]
pub struct Reference {
    pub table_name: String,
    pub count: i64,
}

/// Everything that keeps a supplier from being deleted, the most first. PostgreSQL itself names only the first table it
/// comes to, and whoever cleaned that one up would be stopped by the next.
///
/// The tables are those whose foreign key does not cascade. A new one must be added here.
pub async fn references(id: i64) -> Result<Vec<Reference>> {
    db::query!(
        "SELECT table_name, count FROM (
           SELECT 'own_portal.properties' AS table_name, count(*) FROM own_portal.properties WHERE supplier_id = {id}
           UNION ALL
           SELECT 'own_portal.rooms', count(*) FROM own_portal.rooms WHERE supplier_id = {id}
           UNION ALL
           SELECT 'own_portal.regions', count(*) FROM own_portal.regions WHERE supplier_id = {id}
           UNION ALL
           SELECT 'own_portal.bookings', count(*) FROM own_portal.bookings WHERE supplier_id = {id}
           UNION ALL
           SELECT 'own_portal.booking_lines', count(*) FROM own_portal.booking_lines WHERE supplier_id = {id}
           UNION ALL
           SELECT 'own_portal.live_offer_holds', count(*) FROM own_portal.live_offer_holds WHERE supplier_id = {id}
           UNION ALL
           SELECT 'own_portal.supplier_accounts', count(*) FROM own_portal.supplier_accounts WHERE supplier_id = {id}
         ) AS kept
         WHERE count > 0
         ORDER BY count DESC, table_name COLLATE \"C\""
    )
    .select_as()
    .await
}

/// What the lines booked with a supplier cost us and are not cancelled, in USD.
pub async fn booked_usd(code: &str) -> Result<f64> {
    let cost = db::query!(
        "SELECT coalesce(sum(cost_usd), 0)::float8 FROM own_portal.booking_lines
         WHERE supplier_code = {code} AND is_active AND status <> 'CANCELLED'"
    );
    Ok(cost.scalar().await?.unwrap_or_default())
}
