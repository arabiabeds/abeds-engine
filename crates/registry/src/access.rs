//! Which suppliers a client or an agency may be served, and through which account.
//!
//! An agency never gets more than the ones above it allow, so what counts for it (`effective`) can be less than its own
//! rule. A supplier that has accounts needs one for everybody who may be served by it: without one their bookings would
//! run over our main login. So no change is saved that leaves somebody without.

use std::collections::BTreeMap;

use abeds_auth::internal::Operator;
use abeds_db::supplier_access::{self, Event, Holder, Kind, Rule};
use abeds_db::supplier_accounts::{self, Account};
use abeds_db::{Result, retail_agencies, suppliers};
use abeds_foundation::error::{ApiError, Code};
use jiff::Timestamp;
use laravel::db;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Registry, invalid, no_such, refused};

const MOST_CODES: usize = 50;
const MAX_CODE: usize = 64;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct AccessForm {
    /// Needed, so that nobody opens everything by leaving a field out.
    pub restricted: Option<bool>,
    /// Needed for a restricted one, where an empty list allows nothing.
    pub supplier_codes: Option<Value>,
    /// The account to use by supplier, and `null` to take one away. A supplier that is not named keeps its account.
    pub supplier_accounts: Option<BTreeMap<String, Option<i64>>>,
}

/// What somebody may be served, with everything the page chooses from.
#[derive(Debug, Serialize)]
pub struct AccessPage {
    subject: Subject,
    restricted: bool,
    supplier_codes: Option<Vec<String>>,
    updated_by: String,
    updated_at: Option<Timestamp>,
    available_suppliers: Vec<Available>,
    /// Whether `effective` is what searches really use.
    rules_loaded: bool,
    effective: Effective,
    supplier_accounts: Vec<Choice>,
}

#[derive(Debug, Serialize)]
struct Subject {
    kind: &'static str,
    id: i64,
}

#[derive(Debug, Serialize)]
struct Available {
    code: String,
    name: String,
    active: bool,
}

#[derive(Debug, Serialize)]
struct Effective {
    restricted: bool,
    supplier_codes: Option<Vec<String>>,
}

/// The accounts of one supplier that somebody can have.
#[derive(Debug, Serialize)]
struct Choice {
    supplier_code: String,
    supplier_name: String,
    selected_account_id: Option<i64>,
    /// The account of the nearest agency above, which counts as long as there is none of its own.
    inherited: Option<Inherited>,
    /// Those that belong to nobody else.
    options: Vec<AccountOption>,
}

#[derive(Debug, Serialize)]
struct Inherited {
    account_id: i64,
    account_code: String,
    account_name: String,
    from_agency_id: i64,
    from_agency_name: String,
}

#[derive(Debug, Serialize)]
struct AccountOption {
    id: i64,
    code: String,
    name: String,
    enabled: bool,
}

impl Registry {
    pub async fn access(&self, operator: &Operator, holder: Holder) -> Result<AccessPage> {
        check_exists(operator, holder).await?;
        let rule = supplier_access::rule(holder).await?;
        self.access_page(operator, holder, rule).await
    }

    pub async fn change_access(&self, operator: &Operator, holder: Holder, form: AccessForm) -> Result<AccessPage> {
        let codes = wanted_codes(form.restricted, form.supplier_codes)?;
        let accounts = form.supplier_accounts.unwrap_or_default();
        let organization_id = operator.organization_id;
        db::transaction(async |tx| {
            if !supplier_access::lock(tx, organization_id, holder).await? {
                return Err(missing(holder));
            }
            let known = suppliers::of_organization(organization_id).await?;
            let id_of = |code: &str| {
                known
                    .iter()
                    .find(|supplier| supplier.code == code)
                    .map(|supplier| supplier.id)
            };
            if codes.iter().flatten().any(|code| id_of(code).is_none()) {
                let message = "every code must name a supplier of the organization";
                return Err(invalid("supplier_codes", message));
            }
            supplier_access::set_rule(tx, organization_id, holder, codes.as_deref(), &operator.name).await?;

            let not_there = || {
                let message =
                    "every entry must name a supplier of the organization and one of that supplier's accounts";
                invalid("supplier_accounts", message)
            };
            for (code, &account_id) in &accounts {
                let supplier_id = id_of(&code.trim().to_lowercase()).ok_or_else(not_there)?;
                if let Some(account_id) = account_id {
                    let account = supplier_accounts::lock(tx, supplier_id, account_id).await?;
                    let account = account.ok_or_else(not_there)?;
                    if !account.is_free() && !account.belongs_to(holder) {
                        let message = format!(
                            "supplier account {:?} is already bound to another client or retail agency",
                            account.code
                        );
                        return Err(refused(ApiError::conflict(message)));
                    }
                }
                supplier_accounts::assign(tx, holder, supplier_id, account_id, &operator.name).await?;
            }

            let missing = supplier_accounts::missing(tx, organization_id, holder).await?;
            if !missing.is_empty() {
                let message = format!("choose an account for: {}", missing.join(", "));
                let error = ApiError::new(Code::RuleViolation, message);
                return Err(refused(error.with_detail("supplier_codes", &missing)));
            }
            Ok(())
        })
        .await?;
        let is_reloaded = self.reload_access().await;
        let mut page = self.access(operator, holder).await?;
        // Without the reading the older rules still count.
        page.rules_loaded &= is_reloaded;
        Ok(page)
    }

    /// The changes of a rule, the last one first, and how many there are.
    pub async fn access_history(&self, operator: &Operator, holder: Holder, limit: i64) -> Result<(i64, Vec<Event>)> {
        check_exists(operator, holder).await?;
        supplier_access::events(operator.organization_id, holder, limit).await
    }

    async fn access_page(&self, operator: &Operator, holder: Holder, rule: Option<Rule>) -> Result<AccessPage> {
        let organization_id = operator.organization_id;
        let suppliers = suppliers::of_organization(organization_id).await?;
        let own = rule.as_ref().map(|rule| rule.supplier_codes.clone());
        let setup = self.search.setup();
        let (rules_loaded, allowed) = match holder.kind {
            Kind::Client => (setup.access.is_some(), own.clone()),
            Kind::Agency => match setup.access_of(&format!("retail:agency:{}", holder.id)) {
                Some(access) => (true, access.suppliers),
                None => (false, own.clone()),
            },
        };
        let accounts = supplier_accounts::of_organization(organization_id, None).await?;
        let above = match holder.kind {
            Kind::Client => Vec::new(),
            Kind::Agency => retail_agencies::chain(holder.id).await?,
        };
        // From the nearest one up to the root, without the agency itself.
        let above: Vec<(i64, &str)> = above
            .iter()
            .rev()
            .skip(1)
            .map(|level| (level.agency_id, &*level.name))
            .collect();
        let (updated_by, updated_at) = match rule {
            Some(rule) => (rule.updated_by, Some(rule.updated_at)),
            None => Default::default(),
        };
        let available = suppliers.into_iter().map(|supplier| Available {
            active: supplier.status == "active",
            code: supplier.code,
            name: supplier.name,
        });
        Ok(AccessPage {
            subject: Subject {
                kind: holder.kind.as_str(),
                id: holder.id,
            },
            restricted: own.is_some(),
            supplier_codes: own,
            updated_by,
            updated_at,
            available_suppliers: available.collect(),
            rules_loaded,
            effective: Effective {
                restricted: allowed.is_some(),
                supplier_codes: allowed,
            },
            supplier_accounts: choices(accounts, holder, &above),
        })
    }
}

/// What somebody can choose at every supplier with accounts, by the supplier's code.
fn choices(accounts: Vec<Account>, holder: Holder, above: &[(i64, &str)]) -> Vec<Choice> {
    let mut by_supplier: BTreeMap<String, Vec<Account>> = BTreeMap::new();
    for account in accounts {
        by_supplier
            .entry(account.supplier_code.clone())
            .or_default()
            .push(account);
    }
    let choice = |(supplier_code, accounts): (String, Vec<Account>)| {
        let is_own = |account: &Account| match holder.kind {
            Kind::Client => account.client_id == Some(holder.id),
            Kind::Agency => account.agency_id == Some(holder.id),
        };
        let inherited = above.iter().find_map(|&(agency_id, agency_name)| {
            let account = accounts.iter().find(|account| account.agency_id == Some(agency_id))?;
            Some(Inherited {
                account_id: account.id,
                account_code: account.code.clone(),
                account_name: account.name.clone(),
                from_agency_id: agency_id,
                from_agency_name: agency_name.to_owned(),
            })
        });
        Choice {
            supplier_code,
            supplier_name: accounts
                .first()
                .map(|account| account.supplier_name.clone())
                .unwrap_or_default(),
            selected_account_id: accounts
                .iter()
                .find(|account| is_own(account))
                .map(|account| account.id),
            inherited,
            options: accounts
                .iter()
                .filter(|account| is_own(account) || (account.client_id.is_none() && account.agency_id.is_none()))
                .map(|account| AccountOption {
                    id: account.id,
                    code: account.code.clone(),
                    name: account.name.clone(),
                    enabled: account.enabled,
                })
                .collect(),
        }
    };
    by_supplier.into_iter().map(choice).collect()
}

/// The codes to store: in lower case, sorted, and each once. `None` for no rule.
fn wanted_codes(restricted: Option<bool>, codes: Option<Value>) -> Result<Option<Vec<String>>> {
    let field = "supplier_codes";
    let restricted = restricted.ok_or_else(|| invalid("restricted", "restricted is required"))?;
    let codes: Option<Vec<String>> = codes
        .map(serde_json::from_value)
        .transpose()
        .map_err(|_| invalid(field, "supplier_codes must be an array of strings"))?;
    let Some(mut codes) = codes else {
        if restricted {
            let message = "supplier_codes is required when restricted is true (an empty array serves nothing)";
            return Err(invalid(field, message));
        }
        return Ok(None);
    };
    if !restricted {
        return match codes.is_empty() {
            true => Ok(None),
            false => Err(invalid(field, "supplier_codes must be empty when restricted is false")),
        };
    }
    if codes.len() > MOST_CODES {
        return Err(invalid(field, format!("at most {MOST_CODES} supplier codes")));
    }
    if codes.iter().any(|code| code.trim().is_empty() || code.len() > MAX_CODE) {
        let message = format!("each code must be a non-empty string of at most {MAX_CODE} characters");
        return Err(invalid(field, message));
    }
    for code in &mut codes {
        *code = code.trim().to_lowercase();
    }
    codes.sort_unstable();
    codes.dedup();
    Ok(Some(codes))
}

async fn check_exists(operator: &Operator, holder: Holder) -> Result<()> {
    if supplier_access::exists(operator.organization_id, holder).await? {
        Ok(())
    } else {
        Err(missing(holder))
    }
}

fn missing(holder: Holder) -> laravel::Error {
    no_such(match holder.kind {
        Kind::Client => "client",
        Kind::Agency => "agency",
    })
}
