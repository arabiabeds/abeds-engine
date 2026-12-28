//! What an agency can spend, what it owes and what it is owed.

use abeds_auth::retail::{Permission, RetailPrincipal};
use abeds_db::credit::{self, AgencyCredit};
use abeds_db::retail_ledger::{self, Commissions, Entry};
use abeds_db::{Result, client_links, retail_agencies};
use abeds_foundation::error::{ApiError, Code};
use laravel::db;
use serde::Deserialize;

use crate::{OperatorDesk, RetailService, input, lacks, no_such, reach, refused, require};

const MAX_PAYMENT: f64 = 1e9;
const MAX_NOTE: usize = 500;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct NewPayment {
    /// In the agency's credit currency.
    pub amount: f64,
    pub note: String,
}

impl RetailService {
    /// Whoever books against the limit sees it too, not only whoever looks after the money.
    pub async fn credit(&self, who: &RetailPrincipal, agency_id: i64) -> Result<AgencyCredit> {
        let permissions = [
            Permission::ViewFinance,
            Permission::ManageSubagencies,
            Permission::PayWithCredit,
        ];
        if !permissions.into_iter().any(|permission| who.can(permission)) {
            return Err(lacks(Permission::ViewFinance));
        }
        reach(who, agency_id).await?;
        credit::of_agency(agency_id).await?.ok_or_else(|| no_such("agency"))
    }

    /// The newest rows of an agency's ledger, and how many there are.
    pub async fn ledger(
        &self,
        who: &RetailPrincipal,
        agency_id: i64,
        limit: i64,
        offset: i64,
    ) -> Result<(i64, Vec<Entry>)> {
        require(who, Permission::ViewFinance)?;
        reach(who, agency_id).await?;
        retail_ledger::entries(agency_id, limit, offset).await
    }

    /// What we owe the user's agency and everything below it for card payments.
    pub async fn commissions(&self, who: &RetailPrincipal, limit: i64, offset: i64) -> Result<Commissions> {
        require(who, Permission::ViewFinance)?;
        retail_ledger::commissions(who.user.agency_id, limit, offset).await
    }

    /// Notes that an agency below has paid. Whoever received the money says so, never the agency itself.
    pub async fn record_payment(&self, who: &RetailPrincipal, agency_id: i64, payment: NewPayment) -> Result<Entry> {
        require(who, Permission::ManageSubagencies)?;
        if reach(who, agency_id).await?.depth == 0 {
            let message = "a payment is recorded by the agency that received it -- your parent agency records yours";
            return Err(refused(ApiError::forbidden(message)));
        }
        pay(agency_id, payment, &who.actor()).await
    }
}

/// What root agencies owe us, and what they paid.
impl OperatorDesk<'_> {
    /// The newest rows of an agency's ledger, how many there are, and what it can spend.
    pub async fn ledger(&self, agency_id: i64, limit: i64, offset: i64) -> Result<(i64, Vec<Entry>, AgencyCredit)> {
        self.reach(agency_id).await?;
        let (total, entries) = retail_ledger::entries(agency_id, limit, offset).await?;
        let credit = credit::of_agency(agency_id).await?.ok_or_else(|| no_such("agency"))?;
        Ok((total, entries, credit))
    }

    /// Notes that a root agency has paid us.
    pub async fn record_payment(&self, agency_id: i64, payment: NewPayment) -> Result<Entry> {
        if let Some(client) = client_links::client_that_pays(self.operator.organization_id, agency_id).await? {
            let message = "this agency's credit is the linked API client's; record the payment on the client";
            let error = ApiError::conflict(message)
                .with_detail("reason", &"payments_recorded_on_client")
                .with_detail("client_id", &client);
            return Err(refused(error));
        }
        if self.reach(agency_id).await?.parent_id.is_some() {
            let message = "this agency pays its parent agency, not ArabiaBeds; its parent records the payment";
            return Err(refused(ApiError::new(Code::RuleViolation, message)));
        }
        pay(agency_id, payment, &self.operator.name).await
    }
}

async fn pay(agency_id: i64, payment: NewPayment, actor: &str) -> Result<Entry> {
    let amount = (payment.amount * 100.0).round() / 100.0;
    if amount <= 0.0 || payment.amount > MAX_PAYMENT {
        return Err(input::invalid("amount", "amount must be a positive number"));
    }
    let note = payment.note.trim();
    if note.len() > MAX_NOTE {
        return Err(input::invalid("note", "the note is limited to 500 characters"));
    }
    db::transaction(async |tx| {
        let agency = retail_agencies::lock(tx, agency_id).await?;
        let agency = agency.ok_or_else(|| no_such("agency"))?;
        retail_ledger::add_payment(tx, agency_id, amount, &agency.credit_currency, note, actor).await
    })
    .await
}
