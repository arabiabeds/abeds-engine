//! What a tenant may be served: which suppliers, through which accounts, and where it sells.
//!
//! A tenant is who a search, a quote and a booking belong to:
//!
//! | Tenant | Who | Its rule |
//! | --- | --- | --- |
//! | an API key | a client | its own; without one, every supplier |
//! | `retail:agency:<id>` | a retail agency | what it and all its ancestors allow |
//! | `portal:<name>` or empty | our own staff | none ever applies |
//!
//! Nothing here may ever widen what a tenant sees. An agency that is unknown or whose chain is broken
//! gets nothing, because the rule that is missing could be the one that forbids. As long as no rules
//! were read at all, whoever holds them has to refuse everybody but our own staff.

use abeds_db::supplier_access::{Agency, Subject, SupplierAccess};
use hashbrown::{HashMap, HashSet};

const RETAIL_AGENCY: &str = "retail:agency:";
const PORTAL: &str = "portal:";

/// What one tenant may be served.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Access {
    /// In lower case and sorted. `None` is every supplier and an empty list is none.
    pub suppliers: Option<Vec<String>>,
    /// The account to use instead of the main one, by supplier code in lower case. It is listed also
    /// when it is switched off: the supplier is then closed for the tenant.
    pub accounts: HashMap<String, i64>,
    /// The country it sells in, ISO 3166-1 alpha-2; empty when nobody has set one.
    pub point_of_sale: String,
}

impl Access {
    /// Allows nothing.
    fn nothing() -> Self {
        Self {
            suppliers: Some(Vec::new()),
            ..Self::default()
        }
    }

    pub fn allows(&self, supplier_code: &str) -> bool {
        self.suppliers
            .as_ref()
            .is_none_or(|codes| codes.contains(&code(supplier_code)))
    }

    pub fn account(&self, supplier_code: &str) -> Option<i64> {
        self.accounts.get(&code(supplier_code)).copied()
    }

    /// Leaves only the suppliers that `codes` names too.
    fn restrict(&mut self, codes: &[String]) {
        let mut codes: Vec<String> = codes.iter().map(|other| code(other)).collect();
        codes.retain(|code| !code.is_empty() && self.allows(code));
        codes.sort_unstable();
        codes.dedup();
        self.suppliers = Some(codes);
    }
}

/// The rules of all tenants. It is replaced as a whole when one of them changes.
#[derive(Clone, Debug, Default)]
pub struct AccessRules {
    clients: HashMap<String, Access>,
    /// Every agency there is, also one without any rule.
    agencies: HashMap<i64, Access>,
}

impl AccessRules {
    pub fn new(rows: &SupplierAccess) -> Self {
        let mut clients: HashMap<String, Access> = HashMap::new();
        for rule in rows.clients.iter().filter(|rule| !rule.api_key.trim().is_empty()) {
            let access = clients.entry(rule.api_key.trim().to_owned()).or_default();
            access.restrict(&rule.supplier_codes);
        }
        for client in rows
            .client_countries
            .iter()
            .filter(|row| !row.api_key.trim().is_empty())
        {
            let access = clients.entry(client.api_key.trim().to_owned()).or_default();
            access.point_of_sale = client.country_code.trim().to_owned();
        }

        let mut accounts_of: HashMap<i64, HashMap<String, i64>> = HashMap::new();
        for binding in &rows.accounts {
            let supplier = code(&binding.supplier_code);
            if supplier.is_empty() || binding.account_id <= 0 {
                continue;
            }
            let accounts = match &binding.subject {
                Subject::Client { api_key } if api_key.trim().is_empty() => continue,
                Subject::Client { api_key } => &mut clients.entry(api_key.trim().to_owned()).or_default().accounts,
                Subject::Agency { id } => accounts_of.entry(*id).or_default(),
            };
            accounts.insert(supplier, binding.account_id);
        }

        let by_id: HashMap<i64, &Agency> = rows.agencies.iter().map(|agency| (agency.id, agency)).collect();
        let agencies = rows.agencies.iter().map(|agency| {
            let access = access_of(agency, &by_id, &accounts_of);
            (agency.id, access)
        });
        Self {
            clients,
            agencies: agencies.collect(),
        }
    }

    pub fn of(&self, tenant: &str) -> Access {
        if is_our_own(tenant) {
            return Access::default();
        }
        let Some(agency) = tenant.strip_prefix(RETAIL_AGENCY) else {
            return self.clients.get(tenant).cloned().unwrap_or_default();
        };
        let access = agency.parse().ok().and_then(|id: i64| self.agencies.get(&id));
        access.cloned().unwrap_or_else(Access::nothing)
    }
}

/// Whether no rule ever applies to the tenant.
pub fn is_our_own(tenant: &str) -> bool {
    tenant.is_empty() || tenant.starts_with(PORTAL)
}

/// Walks from the agency up to its root. Every rule on the way narrows what is allowed; of the
/// accounts and countries the nearest one counts.
fn access_of(
    agency: &Agency,
    by_id: &HashMap<i64, &Agency>,
    accounts_of: &HashMap<i64, HashMap<String, i64>>,
) -> Access {
    let mut access = Access::default();
    // The database does not allow a circle. If there is one all the same, the walk ends.
    let mut seen = HashSet::new();
    let mut current = agency;
    while seen.insert(current.id) {
        if let Some(codes) = &current.supplier_codes {
            access.restrict(codes);
        }
        for (supplier, &account) in accounts_of.get(&current.id).into_iter().flatten() {
            access.accounts.entry_ref(supplier).or_insert(account);
        }
        if access.point_of_sale.is_empty() {
            access.point_of_sale = current.country_code.as_deref().unwrap_or_default().trim().to_owned();
        }
        let Some(parent) = current.parent_id.filter(|&id| id != 0) else {
            break;
        };
        let Some(parent) = by_id.get(&parent) else {
            access.suppliers = Some(Vec::new());
            break;
        };
        current = parent;
    }
    access
}

fn code(supplier_code: &str) -> String {
    supplier_code.trim().to_lowercase()
}
