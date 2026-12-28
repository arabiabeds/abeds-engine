//! Which suppliers a client or an agency may be served, and through which account.
//!
//! These are the rows as they are stored. What a subject may see follows from its whole chain of
//! agencies, so whoever resolves them needs all of them, from one moment: [`load`]. When it fails,
//! nobody may be treated as unrestricted.
//!
//! A subject without a rule may be served everything; a rule with an empty list allows nothing. The
//! types keep the two apart, and so must everything built on them.
//!
//! The second half is for our own staff, who look at the rule of one [`Holder`] and change it. Every change is noted.

use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, Transaction};
use serde::{Deserialize, Serialize};

use crate::text_array::TextArray;

/// Every rule and binding of all organizations.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SupplierAccess {
    pub clients: Vec<ClientRule>,
    /// Every agency, with a rule or without.
    pub agencies: Vec<Agency>,
    pub accounts: Vec<AccountBinding>,
    pub client_countries: Vec<ClientCountry>,
}

/// The rule of an API client. A client without one is not listed.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct ClientRule {
    pub api_key: String,
    pub supplier_codes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Agency {
    pub id: i64,
    pub parent_id: Option<i64>,
    /// Its own rule; an agency never gets more than its ancestors allow.
    pub supplier_codes: Option<Vec<String>>,
    /// Where it sells; without one its nearest ancestor's counts.
    pub country_code: Option<String>,
}

/// An account that must be used for a subject instead of the supplier's main one. Bindings to a
/// disabled account are listed too: for that subject the supplier is closed, and the main account
/// must not step in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountBinding {
    pub subject: Subject,
    pub supplier_code: String,
    pub account_id: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Subject {
    Client { api_key: String },
    Agency { id: i64 },
}

/// Where an API client sells.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct ClientCountry {
    pub api_key: String,
    pub country_code: String,
}

/// Reads everything with one statement, which sees one moment: a change in between cannot pair the
/// old rule of an agency with the new one of its parent. A client without an API key cannot search
/// and is left out.
pub async fn load() -> Result<SupplierAccess> {
    #[derive(db::FromRow)]
    struct Stored {
        #[db(json)]
        clients: Vec<ClientRule>,
        #[db(json)]
        agencies: Vec<Agency>,
        #[db(json)]
        client_countries: Vec<ClientCountry>,
        #[db(json)]
        bindings: Vec<Binding>,
    }

    #[derive(Deserialize)]
    struct Binding {
        api_key: Option<String>,
        agency_id: Option<i64>,
        supplier_code: String,
        account_id: i64,
    }

    let stored: Option<Stored> = db::query!(
        "SELECT
           (SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'api_key', c.api_key, 'supplier_codes', r.supplier_codes) ORDER BY c.id), '[]')
              FROM own_portal.supplier_access_rules r
              JOIN own_portal.clients c ON c.id = r.client_id
             WHERE c.api_key IS NOT NULL) AS clients,
           (SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'id', a.id, 'parent_id', a.parent_id, 'supplier_codes', r.supplier_codes,
                       'country_code', a.country_code) ORDER BY a.id), '[]')
              FROM own_portal.retail_agencies a
              LEFT JOIN own_portal.supplier_access_rules r ON r.retail_agency_id = a.id) AS agencies,
           (SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'api_key', api_key, 'country_code', country_code) ORDER BY id), '[]')
              FROM own_portal.clients
             WHERE api_key IS NOT NULL AND country_code IS NOT NULL) AS client_countries,
           (SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'api_key', c.api_key, 'agency_id', sa.retail_agency_id, 'supplier_code', s.code,
                       'account_id', sa.id) ORDER BY s.code, sa.id), '[]')
              FROM own_portal.supplier_accounts sa
              JOIN own_portal.suppliers s ON s.id = sa.supplier_id
              LEFT JOIN own_portal.clients c ON c.id = sa.client_id
             WHERE c.api_key IS NOT NULL OR sa.retail_agency_id IS NOT NULL) AS bindings"
    )
    .select_one_as()
    .await?;
    let stored = stored.ok_or_else(|| laravel::Error::msg("the supplier access rules were not returned"))?;

    // An account may be bound to a client and to an agency at once.
    let accounts = stored.bindings.into_iter().flat_map(|binding| {
        let client = binding.api_key.map(|api_key| Subject::Client { api_key });
        let agency = binding.agency_id.map(|id| Subject::Agency { id });
        client.into_iter().chain(agency).map(move |subject| AccountBinding {
            subject,
            supplier_code: binding.supplier_code.clone(),
            account_id: binding.account_id,
        })
    });
    Ok(SupplierAccess {
        clients: stored.clients,
        agencies: stored.agencies,
        accounts: accounts.collect(),
        client_countries: stored.client_countries,
    })
}

/// Whether something belongs to an API client or to a retail agency.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Client,
    Agency,
}

impl Kind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Client => "client",
            Self::Agency => "retail_agency",
        }
    }
}

/// The client or the agency that a rule and an account are for.
#[derive(Clone, Copy, Debug)]
pub struct Holder {
    pub kind: Kind,
    pub id: i64,
}

impl Holder {
    /// Its id in the column for clients and in the one for agencies.
    #[must_use]
    pub fn ids(self) -> (Option<i64>, Option<i64>) {
        match self.kind {
            Kind::Client => (Some(self.id), None),
            Kind::Agency => (None, Some(self.id)),
        }
    }
}

/// The rule of one holder. An empty list allows nothing.
#[derive(Clone, Debug, db::FromRow)]
pub struct Rule {
    #[db(json)]
    pub supplier_codes: Vec<String>,
    pub updated_by: String,
    pub updated_at: Timestamp,
}

/// A change of a rule. `None` is "no rule", which allows everything.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Event {
    pub id: i64,
    pub kind: String,
    pub subject_id: i64,
    #[db(json)]
    pub before: Option<Vec<String>>,
    #[db(json)]
    pub after: Option<Vec<String>>,
    pub actor: String,
    pub created_at: Timestamp,
}

/// Whether the organization has this client or agency.
pub async fn exists(organization_id: i64, holder: Holder) -> Result<bool> {
    let (client_id, agency_id) = holder.ids();
    let exists = db::query!(
        "SELECT EXISTS (SELECT 1 FROM own_portal.clients
                        WHERE id = {client_id} AND organization_id = {organization_id})
             OR EXISTS (SELECT 1 FROM own_portal.retail_agencies
                        WHERE id = {agency_id} AND organization_id = {organization_id})"
    );
    Ok(exists.scalar().await? == Some(true))
}

/// Keeps the access of a client or an agency from being changed twice at once. Says whether the organization has it.
pub async fn lock(tx: &mut Transaction<'_>, organization_id: i64, holder: Holder) -> Result<bool> {
    let id = holder.id;
    let locked: Option<i64> = match holder.kind {
        Kind::Client => {
            db::query!(
                tx,
                "SELECT id FROM own_portal.clients
                 WHERE id = {id} AND organization_id = {organization_id} FOR UPDATE"
            )
            .scalar()
            .await?
        }
        Kind::Agency => {
            db::query!(
                tx,
                "SELECT id FROM own_portal.retail_agencies
                 WHERE id = {id} AND organization_id = {organization_id} FOR UPDATE"
            )
            .scalar()
            .await?
        }
    };
    Ok(locked.is_some())
}

/// `None` for a holder without a rule.
pub async fn rule(holder: Holder) -> Result<Option<Rule>> {
    let (client_id, agency_id) = holder.ids();
    db::query!(
        "SELECT to_jsonb(supplier_codes) AS supplier_codes, updated_by, updated_at
         FROM own_portal.supplier_access_rules
         WHERE client_id = {client_id} OR retail_agency_id = {agency_id}"
    )
    .select_one_as()
    .await
}

/// Replaces the rule of a [locked](lock) holder and notes the change. A rule that stays the same is not touched.
///
/// The codes are compared and stored as they come: in lower case, sorted, and each once.
pub async fn set_rule(
    tx: &mut Transaction<'_>,
    organization_id: i64,
    holder: Holder,
    codes: Option<&[String]>,
    actor: &str,
) -> Result<()> {
    #[derive(db::FromRow)]
    struct Old {
        #[db(json)]
        supplier_codes: Vec<String>,
    }

    let (client_id, agency_id) = holder.ids();
    let old: Option<Old> = db::query!(
        tx,
        "SELECT to_jsonb(supplier_codes) AS supplier_codes FROM own_portal.supplier_access_rules
         WHERE client_id = {client_id} OR retail_agency_id = {agency_id}"
    )
    .select_one_as()
    .await?;
    let before = old.map(|old| old.supplier_codes);
    if before.as_deref() == codes {
        return Ok(());
    }

    let after = codes.map(TextArray);
    if codes.is_none() {
        db::query!(
            tx,
            "DELETE FROM own_portal.supplier_access_rules WHERE client_id = {client_id} OR retail_agency_id = {agency_id}"
        )
        .delete()
        .await?;
    } else if before.is_none() {
        db::query!(
            tx,
            "INSERT INTO own_portal.supplier_access_rules
                 (organization_id, client_id, retail_agency_id, supplier_codes, created_by, updated_by)
             VALUES ({organization_id}, {client_id}, {agency_id}, {after}::text[], {actor}, {actor})"
        )
        .insert()
        .await?;
    } else {
        db::query!(
            tx,
            "UPDATE own_portal.supplier_access_rules
                SET supplier_codes = {after}::text[], updated_by = {actor}, updated_at = now()
              WHERE client_id = {client_id} OR retail_agency_id = {agency_id}"
        )
        .update()
        .await?;
    }

    let before = before.as_deref().map(TextArray);
    let kind = holder.kind.as_str();
    db::query!(
        tx,
        "INSERT INTO own_portal.supplier_access_rule_events
             (organization_id, subject_kind, subject_id, before_codes, after_codes, actor)
         VALUES ({organization_id}, {kind}, {holder.id}, {before}::text[], {after}::text[], {actor})"
    )
    .insert()
    .await?;
    Ok(())
}

/// The changes of a rule, the last one first, and how many there are.
pub async fn events(organization_id: i64, holder: Holder, limit: i64) -> Result<(i64, Vec<Event>)> {
    let kind = holder.kind.as_str();
    let total = db::query!(
        "SELECT count(*) FROM own_portal.supplier_access_rule_events
         WHERE organization_id = {organization_id} AND subject_kind = {kind} AND subject_id = {holder.id}"
    );
    let events = db::query!(
        "SELECT id, subject_kind AS kind, subject_id, to_jsonb(before_codes) AS before,
                to_jsonb(after_codes) AS after, actor, created_at
         FROM own_portal.supplier_access_rule_events
         WHERE organization_id = {organization_id} AND subject_kind = {kind} AND subject_id = {holder.id}
         ORDER BY created_at DESC, id DESC LIMIT {limit}"
    );
    let total = total.scalar().await?.unwrap_or_default();
    Ok((total, events.select_as().await?))
}
