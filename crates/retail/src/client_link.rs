//! An API client and a root agency that are the same customer.
//!
//! ```text
//! credit_source   client          both sell on the client's limit, and what the agency owes counts there
//!                 retail_ledger   each has its own limit
//! ```
//!
//! The link also lets the agency see the client's bookings. A client has one agency at most and an agency one client. Only
//! a root can have one, because everybody below it owes the agency above and not us, and only one with its credit in USD,
//! because a client's limit is in USD.
//!
//! Whoever changes a link first locks the client, then the agency, and the link last: see `abeds_db::credit`.

use abeds_auth::internal::Operator;
use abeds_db::client_links::{self, CLIENT, ClientName, Event, Happened, Link, RETAIL_LEDGER};
use abeds_db::clients::Client;
use abeds_db::retail_agencies::{self, Agency};
use abeds_db::{Result, retail_ledger};
use abeds_foundation::error::ApiError;
use jiff::Timestamp;
use laravel::db::{self, Transaction};
use serde::{Deserialize, Serialize};

use crate::{ClientAccount, OperatorDesk, input, no_such, refused};

const ACTIVE: &str = "active";
const SUSPENDED: &str = "suspended";

/// The link as a part of its client.
#[derive(Debug, Serialize)]
pub struct LinkView {
    pub agency_id: i64,
    pub agency_name: String,
    pub agency_status: String,
    pub credit_source: String,
    /// `client`, or `client_and_agency` when each pays for itself.
    pub payments_recorded_on: &'static str,
    pub agency_suspended_by_client: bool,
    pub linked_at: Timestamp,
    pub linked_by: String,
    pub updated_at: Timestamp,
    pub updated_by: String,
}

impl From<Link> for LinkView {
    fn from(link: Link) -> Self {
        Self {
            agency_id: link.agency_id,
            agency_name: link.agency_name,
            agency_status: link.agency_status,
            payments_recorded_on: if link.credit_source == RETAIL_LEDGER {
                "client_and_agency"
            } else {
                "client"
            },
            credit_source: link.credit_source,
            agency_suspended_by_client: link.agency_suspended_by_client,
            linked_at: link.created_at,
            linked_by: link.created_by,
            updated_at: link.updated_at,
            updated_by: link.updated_by,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct LinkForm {
    pub agency_id: Option<i64>,
    pub credit_source: String,
}

/// Every root agency, and why some of them cannot be chosen.
#[derive(Debug, Serialize)]
pub struct Candidates {
    pub client_id: i64,
    pub client_linked_agency_id: Option<i64>,
    /// Why this client can have no other agency, whichever it is.
    pub client_ineligible_reason: Option<&'static str>,
    pub agencies: Vec<Candidate>,
}

#[derive(Debug, Serialize)]
pub struct Candidate {
    pub id: i64,
    pub name: String,
    pub status: String,
    pub credit_limit: f64,
    pub credit_currency: String,
    pub eligible: bool,
    pub ineligible_reason: Option<&'static str>,
    pub linked_client: Option<ClientName>,
}

/// What a link would do, before anybody makes it.
#[derive(Debug, Serialize)]
pub struct Preview {
    pub client_id: i64,
    pub agency_id: i64,
    pub agency_name: String,
    pub credit_source: String,
    pub action: Action,
    pub eligible: bool,
    pub ineligible_reason: Option<&'static str>,
    pub ineligible_message: Option<String>,
    pub client: ClientSide,
    pub agency: AgencySide,
    /// What both could spend on one limit. `null` when they keep their own, or when their money cannot be added up.
    pub combined: Option<Combined>,
    /// How much less the client can spend, because the agency's debt begins to count.
    pub partner_available_drop_usd: Option<f64>,
    /// What stays on the agency's own ledger when it no longer sells on the client's limit.
    pub website_balance_usd: Option<f64>,
    pub warnings: Vec<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Link,
    ChangeCreditSource,
    /// They are linked like that already.
    None,
}

#[derive(Debug, Serialize)]
pub struct ClientSide {
    pub credit_limit_usd: Option<f64>,
    pub credit_paid_usd: f64,
    pub credit_used_usd: f64,
    pub credit_available_usd: Option<f64>,
    pub unlimited: bool,
    pub status: String,
}

/// The agency's own figures, also when it sells on the client's limit now.
#[derive(Debug, Serialize)]
pub struct AgencySide {
    pub status: String,
    pub credit_limit: f64,
    pub credit_currency: String,
    pub outstanding: f64,
    pub available: f64,
}

#[derive(Debug, Serialize)]
pub struct Combined {
    pub available_usd: Option<f64>,
    pub unlimited: bool,
}

/// Why a client and an agency cannot be linked. The pages have a text of their own for every `reason`.
struct Obstacle {
    reason: &'static str,
    message: String,
}

const CLIENT_HAS_ANOTHER: &str = "client_already_linked";
const CLIENT_IS_SUSPENDED: &str = "client_suspended";
const OTHER_ORGANIZATION: &str = "different_organization";

/// A client and what it is linked to now.
struct Applicant<'a> {
    id: i64,
    organization_id: i64,
    status: &'a str,
    agency_id: Option<i64>,
}

impl Applicant<'_> {
    /// `taken_by` is the client the agency is linked to now.
    fn obstacle(&self, agency: &Agency, taken_by: Option<i64>) -> Option<Obstacle> {
        let has_another = self.agency_id.is_some_and(|linked| linked != agency.id);
        let is_linked_here = self.agency_id == Some(agency.id);
        let (reason, message) = if agency.organization_id != self.organization_id {
            (
                OTHER_ORGANIZATION,
                "the agency belongs to another Organization".to_owned(),
            )
        } else if agency.parent_id.is_some() {
            let message = "the agency has a parent agency; only a root agency can be linked to a client";
            ("agency_not_root", message.to_owned())
        } else if !is_usd(agency) {
            let currency = &agency.credit_currency;
            let message =
                format!("the agency's credit currency is {currency}; only a USD agency can be linked to a client");
            ("credit_currency_not_usd", message)
        } else if has_another {
            (
                CLIENT_HAS_ANOTHER,
                "the client is already linked to another agency".to_owned(),
            )
        } else if taken_by.is_some_and(|client| client != self.id) {
            let message = "the agency is already linked to another client";
            ("agency_already_linked", message.to_owned())
        } else if self.status != ACTIVE && !is_linked_here {
            let message = "a suspended client cannot be newly linked to an agency";
            (CLIENT_IS_SUSPENDED, message.to_owned())
        } else {
            return None;
        };
        Some(Obstacle { reason, message })
    }
}

impl OperatorDesk<'_> {
    pub async fn link_candidates(&self, client_id: i64) -> Result<Candidates> {
        let client = self.reach_client(client_id).await?;
        let organization_id = self.operator.organization_id;
        let mut taken = client_links::clients_by_agency(organization_id).await?;
        let linked_agency = client_links::of_client(client_id).await?.map(|link| link.agency_id);
        let applicant = applicant(&client, linked_agency);
        let agencies = retail_agencies::roots(organization_id).await?;
        let agencies = agencies.into_iter().map(|agency| {
            let linked_client = taken.remove(&agency.id);
            let obstacle = applicant.obstacle(&agency, linked_client.as_ref().map(|client| client.id));
            Candidate {
                id: agency.id,
                name: agency.name,
                status: agency.status,
                credit_limit: agency.credit_limit,
                credit_currency: agency.credit_currency,
                eligible: obstacle.is_none(),
                ineligible_reason: obstacle.map(|obstacle| obstacle.reason),
                linked_client,
            }
        });
        Ok(Candidates {
            client_id,
            client_linked_agency_id: linked_agency,
            client_ineligible_reason: match linked_agency {
                Some(_) => Some(CLIENT_HAS_ANOTHER),
                None if client.credit.status != ACTIVE => Some(CLIENT_IS_SUSPENDED),
                None => None,
            },
            agencies: agencies.collect(),
        })
    }

    /// `agency_id` can be missing for a client that has an agency.
    pub async fn preview_link(&self, client_id: i64, agency_id: Option<i64>, credit_source: &str) -> Result<Preview> {
        check_source(credit_source)?;
        let client = self.reach_client(client_id).await?;
        let link = client_links::of_client(client_id).await?;
        let linked_agency = link.as_ref().map(|link| link.agency_id);
        let Some(agency_id) = agency_id.or(linked_agency) else {
            return Err(input::invalid(
                "agency_id",
                "agency_id is required for a client with no link",
            ));
        };
        let agency = self.reach(agency_id).await?;
        let taken = client_links::clients_by_agency(self.operator.organization_id).await?;
        let taken_by = taken.get(&agency_id).map(|client| client.id);
        let obstacle = applicant(&client, linked_agency).obstacle(&agency, taken_by);
        let action = match &link {
            Some(link) if link.agency_id != agency_id => Action::Link,
            Some(link) if link.credit_source == credit_source => Action::None,
            Some(_) => Action::ChangeCreditSource,
            None => Action::Link,
        };
        let outstanding = retail_ledger::outstanding(agency_id).await?;
        let effect = Effect::of(credit_source, action, &client, is_usd(&agency), outstanding);
        let credit = &client.credit;
        let (reason, message) = obstacle.map(|obstacle| (obstacle.reason, obstacle.message)).unzip();
        Ok(Preview {
            client_id,
            agency_id,
            agency_name: agency.name,
            credit_source: credit_source.to_owned(),
            action,
            eligible: reason.is_none(),
            ineligible_reason: reason,
            ineligible_message: message,
            client: ClientSide {
                credit_limit_usd: credit.limit_usd,
                credit_paid_usd: credit.paid_usd,
                credit_used_usd: credit.booked_usd + credit.web_usd,
                credit_available_usd: credit.available_usd(),
                unlimited: credit.limit_usd.is_none(),
                status: credit.status.clone(),
            },
            agency: AgencySide {
                status: agency.status,
                credit_limit: agency.credit_limit,
                credit_currency: agency.credit_currency,
                outstanding,
                available: agency.credit_limit - outstanding,
            },
            combined: effect.combined,
            partner_available_drop_usd: effect.drop,
            website_balance_usd: effect.stays,
            warnings: effect.warnings,
        })
    }

    /// Links a client to an agency, or changes whose limit counts for the two. Says whether the link is new.
    pub async fn link_client(&self, client_id: i64, form: LinkForm) -> Result<(bool, ClientAccount)> {
        let Some(agency_id) = form.agency_id.filter(|id| *id > 0) else {
            let message = "agency_id is required and must be a positive integer";
            return Err(input::invalid("agency_id", message));
        };
        let source = &*form.credit_source;
        check_source(source)?;
        let Operator {
            name: actor,
            organization_id,
            ..
        } = self.operator;
        let is_new = db::transaction(async |tx| {
            let status = client_links::lock(tx, *organization_id, client_id).await?;
            let status = status.ok_or_else(|| no_such("client"))?;
            let agency = retail_agencies::lock(tx, agency_id).await?;
            let agency = agency.ok_or_else(|| no_such("agency"))?;
            let link = client_links::locked(tx, client_id).await?;
            let applicant = Applicant {
                id: client_id,
                organization_id: *organization_id,
                status: &status,
                agency_id: link.as_ref().map(|link| link.agency_id),
            };
            let taken_by = client_links::client_of(tx, agency_id).await?;
            if let Some(obstacle) = applicant.obstacle(&agency, taken_by) {
                return Err(obstacle.into_error());
            }
            let happened = match &link {
                None => {
                    client_links::create(tx, client_id, agency_id, source, actor).await?;
                    Happened::Linked { to: source }
                }
                Some(link) if link.credit_source == source => return Ok(false),
                Some(link) => {
                    client_links::change_source(tx, client_id, source, actor).await?;
                    Happened::SourceChanged {
                        from: &link.credit_source,
                        to: source,
                    }
                }
            };
            client_links::note(tx, *organization_id, (client_id, agency_id), happened, actor).await?;
            Ok(link.is_none())
        });
        Ok((is_new.await?, self.client(client_id).await?))
    }

    /// Takes the link away. The agency stays as it is, also when it was suspended with the client: whoever wants it back
    /// says so on the agency itself.
    pub async fn unlink_client(&self, client_id: i64) -> Result<ClientAccount> {
        let Operator {
            name: actor,
            organization_id,
            ..
        } = self.operator;
        db::transaction(async |tx| {
            let client = client_links::lock(tx, *organization_id, client_id).await?;
            client.ok_or_else(|| no_such("client"))?;
            let Some(link) = client_links::locked(tx, client_id).await? else {
                let error = ApiError::not_found("this client has no retail link");
                return Err(refused(error.with_detail("reason", &"not_linked")));
            };
            retail_agencies::lock(tx, link.agency_id).await?;
            client_links::delete(tx, client_id).await?;
            let happened = Happened::Unlinked {
                from: &link.credit_source,
            };
            client_links::note(tx, *organization_id, (client_id, link.agency_id), happened, actor).await
        })
        .await?;
        self.client(client_id).await
    }

    /// The journal of a client's links, the newest first, and how many lines it has.
    pub async fn link_history(&self, client_id: i64, most: i64) -> Result<(i64, Vec<Event>)> {
        self.reach_client(client_id).await?;
        client_links::events(self.operator.organization_id, client_id, most).await
    }
}

/// Lets the agency follow its client, whose status has just changed. The client must be locked.
///
/// An agency that was already suspended has its own reasons. It stays so when the client comes back, and so does one that
/// somebody has decided about in the meantime.
pub(crate) async fn follow(tx: &mut Transaction<'_>, operator: &Operator, client_id: i64, status: &str) -> Result<()> {
    let Some(link) = client_links::locked(tx, client_id).await? else {
        return Ok(());
    };
    let agency = retail_agencies::lock(tx, link.agency_id).await?;
    let agency = agency.ok_or_else(|| no_such("agency"))?;
    let happened = match (status, &*agency.status) {
        (SUSPENDED, ACTIVE) => {
            client_links::note_suspension(tx, client_id, true).await?;
            Happened::AgencySuspended
        }
        // Read again, because only now can nobody change it.
        (ACTIVE, _)
            if client_links::locked(tx, client_id)
                .await?
                .is_some_and(|link| link.agency_suspended_by_client) =>
        {
            client_links::note_suspension(tx, client_id, false).await?;
            if agency.status != SUSPENDED {
                return Ok(());
            }
            Happened::AgencyReactivated
        }
        _ => return Ok(()),
    };
    retail_agencies::set_status(tx, agency.id, status, &operator.name).await?;
    let pair = (client_id, agency.id);
    client_links::note(tx, operator.organization_id, pair, happened, &operator.name).await
}

/// What happens to the money of both.
#[derive(Default)]
struct Effect {
    combined: Option<Combined>,
    drop: Option<f64>,
    stays: Option<f64>,
    warnings: Vec<&'static str>,
}

impl Effect {
    /// `outstanding` is what the agency owes, in its own currency. Only USD can be put against the client's limit.
    fn of(credit_source: &str, action: Action, client: &Client, is_usd: bool, outstanding: f64) -> Self {
        let mut effect = Self::default();
        let credit = &client.credit;
        if credit_source == RETAIL_LEDGER {
            if action == Action::ChangeCreditSource && outstanding != 0.0 {
                effect.stays = Some(outstanding);
                effect.warnings.push("website_balance_stays_on_agency");
            }
            return effect;
        }
        let Some(limit) = credit.limit_usd else {
            effect.combined = is_usd.then_some(Combined {
                available_usd: None,
                unlimited: true,
            });
            effect.warnings.push("website_unlimited");
            return effect;
        };
        if !is_usd {
            return effect;
        }
        // Without the agency's debt, which may count already.
        let available = limit + credit.paid_usd - credit.booked_usd - outstanding;
        effect.combined = Some(Combined {
            available_usd: Some(available),
            unlimited: false,
        });
        if available < 0.0 {
            effect.warnings.push("combined_available_negative");
        }
        if outstanding > 0.0 && action != Action::None {
            effect.drop = Some(outstanding);
            effect.warnings.push("partner_available_drops");
        }
        effect
    }
}

impl Obstacle {
    /// An agency of another organization does not exist for whoever asks.
    fn into_error(self) -> laravel::Error {
        if self.reason == OTHER_ORGANIZATION {
            return no_such("agency");
        }
        refused(ApiError::conflict(self.message).with_detail("reason", &self.reason))
    }
}

fn applicant(client: &Client, agency_id: Option<i64>) -> Applicant<'_> {
    Applicant {
        id: client.credit.client_id,
        organization_id: client.organization_id,
        status: &client.credit.status,
        agency_id,
    }
}

fn is_usd(agency: &Agency) -> bool {
    agency.credit_currency.eq_ignore_ascii_case("USD")
}

fn check_source(source: &str) -> Result<()> {
    if [CLIENT, RETAIL_LEDGER].contains(&source) {
        return Ok(());
    }
    let message = "credit_source must be client or retail_ledger";
    Err(input::invalid("credit_source", message))
}
