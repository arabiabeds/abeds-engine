//! What our own staff does with the agencies: it opens the root agencies, helps one that has locked itself out, notes
//! what they paid, uploads their invoices and sets how the site sells.
//!
//! An operator works for one organization. Whatever belongs to another one does not exist for them. There are no
//! permissions here: whoever has a desk may do all of it, and the route decides who gets one.

use abeds_auth::internal::Operator;
use abeds_db::Result;
use abeds_db::retail_agencies::{self, Agency};

use crate::{RetailService, no_such};

/// The retail site from the other side. The functions stand beside those the agencies have.
pub struct OperatorDesk<'a> {
    pub(crate) retail: &'a RetailService,
    pub(crate) operator: &'a Operator,
}

impl RetailService {
    #[must_use]
    pub fn desk<'a>(&'a self, operator: &'a Operator) -> OperatorDesk<'a> {
        OperatorDesk { retail: self, operator }
    }
}

impl OperatorDesk<'_> {
    /// An agency of the operator's organization, a root or not.
    pub(crate) async fn reach(&self, agency_id: i64) -> Result<Agency> {
        let agency = retail_agencies::find_below(agency_id, agency_id).await?;
        agency
            .filter(|agency| agency.organization_id == self.operator.organization_id)
            .ok_or_else(|| no_such("agency"))
    }
}
