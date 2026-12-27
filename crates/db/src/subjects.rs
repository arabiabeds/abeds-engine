//! Whom an operator can search as: the clients and the agencies of one organization that can buy today.
//!
//! A suspended client is none of them, and neither is an agency with a suspended one anywhere above it: nobody of it can
//! sign in. Whether the key of a client still works is not known here.

use laravel::Result;
use laravel::db;

/// Far more than any organization has.
const MOST_CLIENTS: i64 = 5000;

#[derive(Clone, Debug, db::FromRow)]
pub struct BuyingClient {
    pub id: i64,
    pub name: String,
    pub api_key: String,
}

#[derive(Clone, Debug, db::FromRow)]
pub struct BuyingAgency {
    pub id: i64,
    pub name: String,
    pub default_currency: String,
    /// The names from the root down to the agency itself.
    #[db(json)]
    pub path: Vec<String>,
}

/// Which of them. An empty text means all, and so does a missing id.
#[derive(Clone, Copy, Debug, Default)]
pub struct Wanted<'a> {
    pub organization_id: i64,
    pub id: Option<i64>,
    /// A part of the name.
    pub text: &'a str,
}

/// By name. Those without a key are left out.
pub async fn clients(wanted: Wanted<'_>) -> Result<Vec<BuyingClient>> {
    let Wanted {
        organization_id,
        id,
        text,
    } = wanted;
    db::query!(
        "SELECT id, name, api_key FROM own_portal.clients
         WHERE organization_id = {organization_id} AND status = 'active' AND coalesce(api_key, '') <> ''
           AND ({id}::bigint IS NULL OR id = {id}) AND position(lower({text}) in lower(name)) > 0
         ORDER BY lower(name), id LIMIT {MOST_CLIENTS}"
    )
    .select_as()
    .await
}

/// By name.
pub async fn agencies(wanted: Wanted<'_>, limit: i64) -> Result<Vec<BuyingAgency>> {
    let Wanted {
        organization_id,
        id,
        text,
    } = wanted;
    db::query!(
        "SELECT a.id, a.name, a.default_currency, above.path
         FROM own_portal.retail_agencies a
         CROSS JOIN LATERAL (
             SELECT jsonb_agg(up.name ORDER BY c.depth DESC) AS path, bool_and(up.status = 'active') AS is_active
             FROM own_portal.retail_agency_closure c JOIN own_portal.retail_agencies up ON up.id = c.ancestor_id
             WHERE c.descendant_id = a.id
         ) AS above
         WHERE a.organization_id = {organization_id} AND above.is_active
           AND ({id}::bigint IS NULL OR a.id = {id}) AND position(lower({text}) in lower(a.name)) > 0
         ORDER BY lower(a.name), a.id LIMIT {limit}"
    )
    .select_as()
    .await
}
