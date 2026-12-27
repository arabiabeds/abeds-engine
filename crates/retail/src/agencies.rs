//! The agencies below an agency, and for our own staff those that are nobody else's: who they are, what they pay and
//! where they sell.

use abeds_auth::retail::{Permission, RetailPrincipal};
use abeds_db::client_links::{self, ClientName};
use abeds_db::retail_agencies::{self, Agency};
use abeds_db::retail_users::{self, RetailUser};
use abeds_db::{Result, retail_ledger};
use abeds_foundation::error::{ApiError, Code};
use laravel::db;
use serde::{Deserialize, Deserializer, Serialize};

use crate::{NewUser, OperatorDesk, RetailService, input, no_such, reach, refused, require};

/// An agency gets its own markup of a card payment at once, or later against an invoice.
const CARD_COMMISSION_MODES: [&str; 2] = ["deduct_at_payment", "invoice_refund"];
const STATUSES: [&str; 2] = ["active", "suspended"];
/// Two limits in different currencies are never equal to the cent.
const LIMIT_TOLERANCE: f64 = 0.005;

/// What is empty comes from the agency above, except for the commission: that has to be decided.
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct NewAgency {
    /// The signed-in user's own agency when it is missing. A root has none.
    pub parent_id: Option<i64>,
    pub name: String,
    pub contact_email: String,
    pub contact_phone: String,
    pub default_language: String,
    pub default_currency: String,
    pub commission_percent: Option<f64>,
    /// Empty when it sells where the one above it does. That is looked up each time and never written down here.
    pub country_code: String,
    pub card_commission_mode: String,
    pub credit_limit: f64,
    pub credit_currency: String,
    pub admin: Option<NewUser>,
}

/// What is missing stays as it is.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct AgencyChange {
    pub name: Option<String>,
    pub contact_email: Option<String>,
    pub contact_phone: Option<String>,
    pub default_language: Option<String>,
    pub default_currency: Option<String>,
    /// `Some(None)` is a `null`, which asks to clear it.
    #[serde(deserialize_with = "sent")]
    pub commission_percent: Option<Option<f64>>,
    /// An empty one makes it sell where the agency above it does.
    pub country_code: Option<String>,
    pub card_commission_mode: Option<String>,
    pub status: Option<String>,
    pub credit_limit: Option<f64>,
    pub credit_currency: Option<String>,
}

/// Where an agency comes from what it does not say itself.
struct Above<'a> {
    organization_id: i64,
    parent_id: Option<i64>,
    language: &'a str,
    currency: &'a str,
    credit_currency: &'a str,
}

impl NewAgency {
    async fn check(self, above: Above<'_>) -> Result<(retail_agencies::NewAgency, Option<retail_users::NewUser>)> {
        let mut agency = retail_agencies::NewAgency {
            organization_id: above.organization_id,
            parent_id: above.parent_id,
            name: input::name("name", &self.name)?,
            default_language: match self.default_language {
                language if language.is_empty() => above.language.to_owned(),
                language => input::language("default_language", language)?,
            },
            default_currency: input::currency("default_currency", or(&self.default_currency, above.currency))?,
            card_commission_mode: match self.card_commission_mode {
                mode if mode.is_empty() => CARD_COMMISSION_MODES[0].to_owned(),
                mode => one_of("card_commission_mode", mode, CARD_COMMISSION_MODES)?,
            },
            commission_percent: self.commission_percent.map(input::commission).transpose()?,
            contact_email: input::optional_email("contact_email", &self.contact_email)?,
            contact_phone: self.contact_phone.trim().to_owned(),
            country_code: input::country(&self.country_code)?,
            credit_limit: 0.0,
            credit_currency: String::new(),
        };
        if agency.country_code.is_none() && agency.parent_id.is_none() {
            let message = "country_code is required: the agency's country (ISO 3166-1 alpha-2, e.g. AE), sent to \
                           Expedia as the point of sale";
            return Err(input::invalid("country_code", message));
        }
        let admin = match self.admin {
            Some(admin) => Some(admin.check_first().await?),
            None => None,
        };
        agency.credit_limit = input::credit_limit(self.credit_limit)?;
        agency.credit_currency = input::currency("credit_currency", or(&self.credit_currency, above.credit_currency))?;
        Ok((agency, admin))
    }
}

fn sent<'de, D: Deserializer<'de>>(value: D) -> std::result::Result<Option<Option<f64>>, D::Error> {
    Option::deserialize(value).map(Some)
}

impl AgencyChange {
    /// Whether it touches what the agency above decides.
    fn is_for_the_parent(&self) -> bool {
        self.sets_commission()
            || self.default_currency.is_some()
            || self.status.is_some()
            || self.changes_credit()
            || self.country_code.is_some()
    }

    fn sets_commission(&self) -> bool {
        self.commission_percent.is_some() || self.card_commission_mode.is_some()
    }

    fn changes_credit(&self) -> bool {
        self.credit_limit.is_some() || self.credit_currency.is_some()
    }

    fn apply(self, agency: &mut Agency) -> Result<()> {
        if let Some(name) = self.name {
            agency.name = input::name("name", &name)?;
        }
        if let Some(address) = self.contact_email {
            agency.contact_email = input::optional_email("contact_email", &address)?;
        }
        if let Some(phone) = self.contact_phone {
            agency.contact_phone = phone.trim().to_owned();
        }
        if let Some(language) = self.default_language {
            agency.default_language = input::language("default_language", language)?;
        }
        if let Some(code) = self.default_currency {
            agency.default_currency = input::currency("default_currency", &code)?;
        }
        if let Some(percent) = self.commission_percent {
            agency.commission_percent = percent.map(input::commission).transpose()?;
        }
        if let Some(mode) = self.card_commission_mode {
            agency.card_commission_mode = one_of("card_commission_mode", mode, CARD_COMMISSION_MODES)?;
        }
        if let Some(status) = self.status {
            agency.status = one_of("status", status, STATUSES)?;
        }
        if let Some(limit) = self.credit_limit {
            agency.credit_limit = input::credit_limit(limit)?;
        }
        if let Some(code) = self.credit_currency {
            agency.credit_currency = input::currency("credit_currency", &code)?;
        }
        if let Some(code) = self.country_code {
            agency.country_code = input::country(&code)?;
        }
        Ok(())
    }
}

fn one_of(field: &str, word: String, words: [&str; 2]) -> Result<String> {
    if words.contains(&&*word) {
        return Ok(word);
    }
    let [first, second] = words;
    Err(input::invalid(field, format!("{field} must be {first} or {second}")))
}

impl RetailService {
    /// The user's own agency and everything below it.
    pub async fn agencies(&self, who: &RetailPrincipal) -> Result<Vec<Agency>> {
        require(who, Permission::ManageSubagencies)?;
        let agencies = retail_agencies::all_below(who.user.agency_id).await?;
        Ok(agencies.into_iter().map(|agency| as_seen_by(who, agency)).collect())
    }

    pub async fn agency(&self, who: &RetailPrincipal, id: i64) -> Result<Agency> {
        require(who, Permission::ManageSubagencies)?;
        Ok(as_seen_by(who, reach(who, id).await?))
    }

    /// Opens an agency, with its first user if one is given.
    pub async fn create_agency(&self, who: &RetailPrincipal, new: NewAgency) -> Result<(Agency, Option<RetailUser>)> {
        require(who, Permission::ManageSubagencies)?;
        require(who, Permission::SetCommission)?;
        let parent = reach(who, new.parent_id.unwrap_or(who.user.agency_id)).await?;
        if new.commission_percent.is_none() {
            let message = "commission_percent is required for a sub-agency (0 for none)";
            return Err(input::invalid("commission_percent", message));
        }
        if new.credit_limit > 0.0 {
            let currency = or(&new.credit_currency, &parent.credit_currency).trim().to_uppercase();
            self.check_limit(new.credit_limit, &currency, &parent)?;
        }
        let above = Above {
            organization_id: parent.organization_id,
            parent_id: Some(parent.id),
            language: &parent.default_language,
            currency: &parent.default_currency,
            credit_currency: &parent.credit_currency,
        };
        self.open(new, above, &who.actor()).await
    }

    async fn open(&self, new: NewAgency, above: Above<'_>, actor: &str) -> Result<(Agency, Option<RetailUser>)> {
        let (agency, admin) = new.check(above).await?;
        let created = db::transaction(async |tx| {
            let id = retail_agencies::create(tx, &agency, actor).await?;
            let user_id = match &admin {
                Some(admin) => Some(retail_users::create(tx, id, admin, actor).await?),
                None => None,
            };
            Ok((id, user_id))
        });
        let (id, user_id) = created.await.map_err(|error| {
            if !db::is_unique_violation(&error) {
                return error;
            }
            let message = "an agency with that name already exists at this level, or the admin e-mail is taken";
            refused(ApiError::conflict(message))
        })?;
        self.reload_access().await;
        let admin = match user_id {
            Some(user_id) => retail_users::find(user_id).await?,
            None => None,
        };
        Ok((find(id).await?, admin))
    }

    /// Changes an agency. Of their own agency a user can change the name, the contact and the language. The rest is
    /// for the agency above to decide, or anybody could take away what it earns on them.
    pub async fn update_agency(&self, who: &RetailPrincipal, id: i64, change: AgencyChange) -> Result<Agency> {
        require(who, Permission::ManageSubagencies)?;
        let reached = reach(who, id).await?;
        if reached.depth == 0 && change.is_for_the_parent() {
            let message =
                "your own agency's commission, currency, credit, status and country are set by your parent agency";
            return Err(refused(ApiError::forbidden(message)));
        }
        let actor = who.actor();
        let changed = self.save(id, change, &actor, async |old, change| {
            if change.changes_credit()
                && let Some(parent_id) = old.parent_id
            {
                let parent = find(parent_id).await?;
                let limit = change.credit_limit.unwrap_or(old.credit_limit);
                let currency = change.credit_currency.as_deref().unwrap_or(&old.credit_currency);
                self.check_limit(limit, &currency.trim().to_uppercase(), &parent)?;
            }
            if change.sets_commission() {
                require(who, Permission::SetCommission)?;
            }
            if change.commission_percent == Some(None) {
                let message = "a sub-agency's commission cannot be cleared; set 0 for none";
                return Err(input::invalid("commission_percent", message));
            }
            Ok(())
        });
        Ok(as_seen_by(who, changed.await?))
    }

    /// Writes a change down. `may` looks at the agency as it is, which nobody else can change meanwhile, and decides
    /// whether the change is allowed.
    async fn save(
        &self,
        id: i64,
        change: AgencyChange,
        actor: &str,
        may: impl AsyncFnOnce(&Agency, &AgencyChange) -> Result<()>,
    ) -> Result<Agency> {
        let moves = change.country_code.is_some();
        db::transaction(async |tx| {
            let old = retail_agencies::lock(tx, id).await?.ok_or_else(|| no_such("agency"))?;
            may(&old, &change).await?;
            let sets_currency = change.credit_currency.is_some();
            let mut new = old.clone();
            change.apply(&mut new)?;

            if sets_currency {
                check_currency(tx, &old, &new.credit_currency).await?;
            }
            retail_agencies::update(tx, &new, actor).await?;
            if new.status != old.status {
                retail_agencies::forget_client_suspension(tx, id).await?;
            }
            Ok(())
        })
        .await
        .map_err(|error| {
            if !db::is_unique_violation(&error) {
                return error;
            }
            refused(ApiError::conflict(
                "an agency with that name already exists at this level",
            ))
        })?;
        if moves {
            // Everything below that has no country of its own moves too.
            self.reload_access().await;
        }
        find(id).await
    }

    /// The country the user's agency sells in. The search form offers it as the guests' nationality, so not knowing
    /// it stops nobody.
    pub async fn country(&self, who: &RetailPrincipal) -> String {
        let country = retail_agencies::country_of(who.user.agency_id).await;
        country
            .inspect_err(|error| tracing::warn!(%error, "the country of an agency could not be read"))
            .unwrap_or_default()
            .unwrap_or_default()
    }

    /// An agency hands out parts of its own limit, so none of them can be above it.
    fn check_limit(&self, limit: f64, currency: &str, parent: &Agency) -> Result<()> {
        let theirs = &parent.credit_currency;
        let limit = if currency.eq_ignore_ascii_case(theirs) {
            limit
        } else {
            let converted = self.search.setup().fx.convert(limit, currency, theirs);
            converted.ok_or_else(|| {
                let message = format!("credit in {currency} cannot be compared with {theirs} right now");
                refused(ApiError::new(Code::RuleViolation, message))
            })?
        };
        if limit > parent.credit_limit + LIMIT_TOLERANCE {
            let message = "a sub-agency's credit limit cannot exceed its parent agency's";
            return Err(input::invalid("credit_limit", message));
        }
        Ok(())
    }

    /// The agency is saved by now. If this fails, the reading that comes anyway makes up for it.
    pub(crate) async fn reload_access(&self) {
        if let Err(error) = self.search.reload_access().await {
            tracing::error!(%error, "the supplier rules could not be read again after a change");
        }
    }
}

/// The root agencies, which are customers of ours. Everything below one is its own to look after.
impl OperatorDesk<'_> {
    pub async fn agencies(&self) -> Result<Vec<OperatedAgency>> {
        let roots = retail_agencies::roots(self.operator.organization_id).await?;
        self.with_clients(roots).await
    }

    /// An agency and everything below it.
    pub async fn agency_tree(&self, id: i64) -> Result<Vec<OperatedAgency>> {
        self.reach(id).await?;
        self.with_clients(retail_agencies::all_below(id).await?).await
    }

    /// Opens a root agency. Without a first user nobody could sign in to it.
    pub async fn create_agency(&self, new: NewAgency) -> Result<(Agency, Option<RetailUser>)> {
        if new.parent_id.is_some() {
            let message = "operators create root agencies only; a sub-agency is opened by its parent agency on the \
                           retail host";
            return Err(input::invalid("parent_id", message));
        }
        if new.admin.is_none() {
            let message = "a root agency needs its first admin user, or nobody can sign in to it";
            return Err(input::invalid("admin", message));
        }
        let above = Above {
            organization_id: self.operator.organization_id,
            parent_id: None,
            language: "en",
            currency: "USD",
            credit_currency: "USD",
        };
        self.retail.open(new, above, &self.operator.name).await
    }

    /// Changes a root agency. Without a commission it has our general markup.
    pub async fn update_agency(&self, id: i64, change: AgencyChange) -> Result<OperatedAgency> {
        if self.reach(id).await?.parent_id.is_some() {
            let message = "this agency has a parent agency; its commission and status are the parent's to set";
            return Err(refused(ApiError::new(Code::RuleViolation, message)));
        }
        if change
            .country_code
            .as_deref()
            .is_some_and(|code| code.trim().is_empty())
        {
            let message = "country_code cannot be cleared once set";
            return Err(input::invalid("country_code", message));
        }
        // An agency never gets another parent, so there is nothing left to look at.
        let changed = self.retail.save(id, change, &self.operator.name, async |_, _| Ok(()));
        let agencies = self.with_clients(vec![changed.await?]).await?;
        agencies.into_iter().next().ok_or_else(|| no_such("agency"))
    }

    async fn with_clients(&self, agencies: Vec<Agency>) -> Result<Vec<OperatedAgency>> {
        let mut clients = client_links::clients_by_agency(self.operator.organization_id).await?;
        let with_client = |agency: Agency| OperatedAgency {
            linked_client: clients.remove(&agency.id),
            agency,
        };
        Ok(agencies.into_iter().map(with_client).collect())
    }
}

/// An agency as our own staff sees it. The agency itself is never told that it is linked to a client.
#[derive(Debug, Serialize)]
pub struct OperatedAgency {
    #[serde(flatten)]
    pub agency: Agency,
    pub linked_client: Option<ClientName>,
}

/// What an agency owes is the sum of its ledger, which nobody converts. So its currency stays as soon as there is
/// something in the ledger. One that shares its limit with an API client has the client's currency.
async fn check_currency(tx: &mut db::Transaction<'_>, old: &Agency, currency: &str) -> Result<()> {
    let refuse = |message: &str, reason: &str| {
        let error = ApiError::conflict(message).with_detail("reason", &reason);
        Err(refused(error))
    };
    if currency != "USD" && retail_agencies::is_linked(tx, old.id).await? {
        return refuse(
            "the agency is linked to an API client; its credit currency must stay USD while linked",
            "agency_linked_to_client",
        );
    }
    let changes = !currency.eq_ignore_ascii_case(&old.credit_currency);
    if changes && retail_ledger::has_other_currency(tx, old.id, currency).await? {
        return refuse(
            "the agency's ledger already holds entries in another currency; its credit currency cannot change (the \
             ledger is summed in the agency's currency and never converted)",
            "ledger_in_other_currency",
        );
    }
    Ok(())
}

async fn find(id: i64) -> Result<Agency> {
    let agency = retail_agencies::find_below(id, id).await?;
    agency.ok_or_else(|| no_such("agency"))
}

/// An agency must not know what the one above earns on it.
fn as_seen_by(who: &RetailPrincipal, mut agency: Agency) -> Agency {
    if agency.id == who.user.agency_id {
        agency.commission_percent = None;
    }
    agency
}

fn or<'a>(text: &'a str, otherwise: &'a str) -> &'a str {
    if text.trim().is_empty() { otherwise } else { text }
}
