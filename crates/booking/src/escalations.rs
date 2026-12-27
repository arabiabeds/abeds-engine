//! What our operations have to settle with a supplier, brought to them as Cases in Salesforce.
//!
//! An incident is a booking that the supplier has, or can have, and that the client does not want: they cancel or
//! dispute it there. A price dispute is a supplier that charges more than it had confirmed. Both are written down with
//! the booking ([`incidents`], [`price_disputes`]) and get to Salesforce a little later, so nothing is lost while it
//! cannot be reached.
//!
//! The Case of a price dispute also gets a `Dispute__c`, in which our staff settles amounts with a supplier. That one
//! belongs to the booking in Salesforce, which arrives there by a way of its own. The Case does not wait for it.

mod incident;
mod price_dispute;

use std::sync::Arc;

use abeds_db::creates::Dispute;
use abeds_db::{incidents, price_disputes};
use abeds_salesforce::{Case, Desk, Queue, Salesforce, quoted};
use jiff::civil::Date;
use laravel::Result;
use serde_json::{Value, json};

use crate::{BookingService, post};

/// Where our operations work, and whose the Cases are.
pub struct Escalations {
    salesforce: Arc<Salesforce>,
    desk: Desk,
    incidents: Queue,
    price_disputes: Queue,
}

impl BookingService {
    /// Tells Salesforce what it does not know yet. A failure of the incidents does not hold up the price disputes.
    pub async fn escalate(&self) -> Result<()> {
        let Some(escalations) = &self.escalations else {
            return Ok(());
        };
        let incidents = self.tell_incidents(escalations).await;
        let price_disputes = escalations.tell_price_disputes().await;
        incidents.and(price_disputes)
    }

    async fn tell_incidents(&self, escalations: &Escalations) -> Result<()> {
        while let Some(incident) = incidents::claim_untold().await? {
            let (id, booking_id) = (incident.id, &incident.booking_id);
            let lookup_key = self.lookup_key(&incident);
            match escalations.open_incident(&incident, &lookup_key).await {
                Ok(case) => {
                    let number = case.number.unwrap_or_default();
                    incidents::told(id, &case.id, &number).await?;
                    tracing::warn!(
                        booking_id,
                        number,
                        "our operations have a Case about a booking at its supplier"
                    );
                }
                Err(error) => {
                    tracing::error!(%error, booking_id, "an incident is not in Salesforce yet and is tried again later");
                    incidents::not_told(id, &error.to_string()).await?;
                }
            }
        }
        Ok(())
    }

    /// Our reference as the supplier knows it. When its answer never came only the supplier's connection can say what it
    /// made of the key of the create.
    fn lookup_key(&self, incident: &incidents::Untold) -> String {
        let key = &incident.idempotency_key;
        if !incident.lookup_key.is_empty() || key.is_empty() {
            return incident.lookup_key.clone();
        }
        let setup = self.search.setup();
        let supplier =
            setup
                .connections
                .for_booking(incident.organization_id, &incident.supplier_code, incident.account_id);
        supplier.map_or_else(|| key.clone(), |supplier| supplier.lookup_key(key))
    }

    /// Call it when a booking with a price dispute is stored. The booking stands, so nobody waits for the e-mail.
    pub(crate) fn price_dispute_opened(
        &self,
        itinerary_id: &str,
        booking_id: &str,
        supplier_code: &str,
        supplier_ref_id: Option<&str>,
        dispute: &Dispute,
    ) {
        tracing::warn!(
            itinerary_id,
            supplier_code,
            expected = dispute.expected,
            booked = dispute.booked,
            currency = dispute.currency,
            "a supplier charges more than it had confirmed; a price dispute is open"
        );
        let recipients = post::recipients(self.price_dispute_mail.iter().map(String::as_str));
        if !recipients.is_empty() {
            let reference = supplier_ref_id.unwrap_or_default();
            price_dispute::write(recipients, itinerary_id, booking_id, supplier_code, reference, dispute);
        }
    }
}

impl Escalations {
    /// The queues are named as in Salesforce. With an empty name Salesforce decides by its own rules.
    #[must_use]
    pub fn new(salesforce: Arc<Salesforce>, incidents: &str, price_disputes: &str) -> Self {
        Self {
            desk: Desk::new(salesforce.clone()),
            salesforce,
            incidents: Queue::new(incidents),
            price_disputes: Queue::new(price_disputes),
        }
    }

    async fn open_incident(&self, incident: &incidents::Untold, lookup_key: &str) -> Result<Case> {
        let fields = json!({
            // The one that the team for cancellations works by.
            "Cause__c": "Cancellation / Waiver",
            "Priority": "High",
            "Description": incident::description(incident, lookup_key),
        });
        let (reference, title) = (incident::reference(incident), incident::title(incident));
        self.open(&reference, &title, fields, &self.incidents).await
    }

    async fn tell_price_disputes(&self) -> Result<()> {
        while let Some(dispute) = price_disputes::claim_untold().await? {
            if let Err(error) = self.tell_price_dispute(&dispute).await {
                let id = dispute.id;
                tracing::error!(%error, id, "a price dispute is not in Salesforce yet and is tried again later");
                price_disputes::not_told(id, &error.to_string()).await?;
            }
        }
        Ok(())
    }

    async fn tell_price_dispute(&self, dispute: &price_disputes::Untold) -> Result<()> {
        let id = dispute.id;
        let booking = self.booking_of(dispute).await?;
        let case_id = if let Some(case_id) = &dispute.case_id {
            case_id.clone()
        } else {
            let mut fields = json!({
                "Cause__c": "Other",
                "Priority": "Medium",
                "Description": price_dispute::description(dispute),
            });
            if let Some(booking) = &booking {
                fields["Booking__c"] = booking.as_str().into();
            }
            let (reference, title) = (price_dispute::reference(dispute), price_dispute::title(dispute));
            let case = self.open(&reference, &title, fields, &self.price_disputes).await?;
            let number = case.number.unwrap_or_default();
            price_disputes::case_opened(id, &case.id, &number).await?;
            tracing::warn!(id, number, "our operations have a Case about a price");
            case.id
        };
        let Some(booking) = booking else {
            if dispute.is_old {
                tracing::warn!(id, "a price dispute stays without its booking in Salesforce");
                let why = "the booking did not reach Salesforce within three days; the Case alone carries the dispute";
                return price_disputes::left_at_the_case(id, why).await;
            }
            return price_disputes::wait(id, "waiting for the booking to reach Salesforce").await;
        };

        // A crash can have come between Salesforce and us, as with a Case.
        let query = format!("SELECT Id FROM Dispute__c WHERE Case__c = {} LIMIT 1", quoted(&case_id));
        let dispute_id = if let Some(before) = self.salesforce.id_of(&query).await? {
            before
        } else {
            let fields = price_dispute::fields(dispute, &booking, &case_id);
            self.salesforce.create("Dispute__c", &fields).await?
        };
        price_disputes::told(id, &dispute_id).await
    }

    /// The booking as Salesforce has it, by the supplier's reference or our own. `None` as long as it is not there.
    async fn booking_of(&self, dispute: &price_disputes::Untold) -> Result<Option<String>> {
        let references = [&dispute.supplier_ref_id, &dispute.itinerary_id].map(|reference| reference.trim());
        let references: Vec<_> = references
            .into_iter()
            .filter(|text| !text.is_empty())
            .map(quoted)
            .collect();
        let references = references.join(", ");
        let query = format!(
            "SELECT Id FROM Booking__c WHERE Code__c IN ({references}) OR Agency_Ref_ID__c IN ({references})
             ORDER BY CreatedDate DESC LIMIT 1"
        );
        self.salesforce.id_of(&query).await
    }

    async fn open(&self, reference: &str, title: &str, mut fields: Value, queue: &Queue) -> Result<Case> {
        if let Some(before) = self.desk.find(reference).await? {
            return Ok(before);
        }
        // The rules by which Salesforce ends a Case leave those alone that a system has opened.
        fields["Origin"] = "Automation".into();
        if let Some(queue) = self.desk.id_of(queue).await? {
            fields["OwnerId"] = queue.into();
        }
        self.desk.open(&format!("{reference} {title}"), fields).await
    }
}

fn or_dash(text: &str) -> &str {
    if text.trim().is_empty() { "-" } else { text }
}

fn price(amount: f64, currency: &str) -> String {
    format!("{amount:.2} {currency}")
}

/// `Hotel One (exp:1)`, or what there is of it.
fn with_id(name: &str, id: &str) -> String {
    let id = if id.is_empty() {
        String::new()
    } else {
        format!("({id})")
    };
    or_dash(format!("{name} {id}").trim()).to_owned()
}

fn stay(checkin: Option<Date>, checkout: Option<Date>) -> String {
    let [checkin, checkout] = [checkin, checkout].map(|day| day.map_or_else(|| "-".to_owned(), |day| day.to_string()));
    format!("{checkin} to {checkout}")
}
