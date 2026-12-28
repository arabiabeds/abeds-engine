//! The clients of the partner API, as our own staff looks after them: who they are, how much they may owe and what they
//! paid.
//!
//! A client can be the same customer as a root agency. How the two hang together is in
//! [`client_link`](crate::client_link).

use abeds_db::client_links::{self, Link};
use abeds_db::clients::{self, Client, ClientChange, NewClient, NewPayment, Payment};
use abeds_db::{Error, Result};
use abeds_foundation::error::ApiError;
use jiff::Timestamp;
use laravel::db;
use serde::{Deserialize, Serialize};

use crate::client_link::{self, LinkView};
use crate::{OperatorDesk, input, no_such, refused};

const STATUSES: [&str; 2] = ["active", "suspended"];
const CHANNELS: [&str; 2] = ["api", "website"];
/// The columns take twelve digits before the point.
const MOST_USD: f64 = 1e12;
const PAYMENTS_SHOWN: i64 = 100;

/// A client as it is filled in, new or changed.
///
/// A change leaves alone what is missing, except for the limit: a client without one can buy without end, and the page
/// asks for that by leaving the field empty.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ClientForm {
    pub name: String,
    pub api_key: Option<String>,
    pub credit_limit_usd: Option<f64>,
    /// A new client is always active.
    pub status: String,
    pub notes: Option<String>,
    pub country_code: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ClientPaymentForm {
    pub amount_usd: f64,
    pub reference: String,
    pub note: String,
    pub channel: Option<String>,
}

/// A client with where it stands and the agency it is linked to.
#[derive(Debug, Serialize)]
pub struct ClientAccount {
    pub id: i64,
    pub name: String,
    pub api_key: String,
    pub country_code: Option<String>,
    pub status: String,
    /// `null` for a client without a limit.
    pub credit_limit_usd: Option<f64>,
    /// What counts against the limit: its own bookings, and with a shared limit what the agency owes.
    pub credit_used_usd: f64,
    pub credit_used_api_usd: f64,
    pub credit_used_web_usd: f64,
    pub credit_paid_usd: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credit_available_usd: Option<f64>,
    pub unlimited: bool,
    pub credit_single_limit: bool,
    pub notes: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub retail_link: Option<LinkView>,
}

impl ClientAccount {
    fn new(client: Client, link: Option<Link>) -> Self {
        let credit = client.credit;
        Self {
            id: credit.client_id,
            name: client.name,
            api_key: client.api_key,
            country_code: client.country_code,
            credit_limit_usd: credit.limit_usd,
            credit_used_usd: credit.booked_usd + credit.web_usd,
            credit_used_api_usd: credit.booked_usd,
            credit_used_web_usd: credit.web_usd,
            credit_paid_usd: credit.paid_usd,
            credit_available_usd: credit.available_usd(),
            unlimited: credit.limit_usd.is_none(),
            credit_single_limit: client.shares_limit,
            status: credit.status,
            notes: client.notes,
            created_at: client.created_at,
            updated_at: client.updated_at,
            retail_link: link.map(LinkView::from),
        }
    }
}

impl OperatorDesk<'_> {
    pub async fn clients(&self) -> Result<Vec<ClientAccount>> {
        let organization_id = self.operator.organization_id;
        let clients = clients::of_organization(organization_id).await?;
        let mut links = client_links::by_client(organization_id).await?;
        let account = |client: Client| {
            let link = links.remove(&client.credit.client_id);
            ClientAccount::new(client, link)
        };
        Ok(clients.into_iter().map(account).collect())
    }

    pub async fn client(&self, id: i64) -> Result<ClientAccount> {
        let client = self.reach_client(id).await?;
        Ok(ClientAccount::new(client, client_links::of_client(id).await?))
    }

    pub async fn create_client(&self, form: ClientForm) -> Result<ClientAccount> {
        let name = form.name.trim();
        if name.is_empty() {
            return Err(input::invalid("name", "name is required"));
        }
        let country = input::country(form.country_code.as_deref().unwrap_or_default())?;
        let Some(country_code) = country else {
            let message = "country_code is required: the client's country (ISO 3166-1 alpha-2, e.g. AE), sent to \
                           Expedia as the point of sale";
            return Err(input::invalid("country_code", message));
        };
        let api_key = form.api_key.unwrap_or_default();
        self.check_key(&api_key)?;
        check_limit(form.credit_limit_usd)?;

        let new = NewClient {
            organization_id: self.operator.organization_id,
            name: name.to_owned(),
            api_key,
            credit_limit_usd: form.credit_limit_usd,
            country_code,
            notes: form.notes.unwrap_or_default(),
        };
        let id = clients::create(&new, &self.operator.name).await.map_err(|error| {
            taken(
                error,
                format!("a client named {} (or that API key) already exists", new.name),
            )
        })?;
        self.retail.reload_access().await;
        self.client(id).await
    }

    /// Changes a client. An agency it is linked to stops selling when the client is suspended, and goes on with it.
    pub async fn update_client(&self, id: i64, form: ClientForm) -> Result<ClientAccount> {
        let status = form.status.trim().to_lowercase();
        if !status.is_empty() && !STATUSES.contains(&&*status) {
            return Err(input::invalid("status", "status must be active or suspended"));
        }
        let country_code = match form.country_code {
            Some(code) => match input::country(&code)? {
                Some(code) => Some(code),
                None => {
                    return Err(input::invalid(
                        "country_code",
                        "country_code cannot be cleared once set",
                    ));
                }
            },
            None => None,
        };
        if let Some(key) = &form.api_key {
            self.check_key(key)?;
        }
        check_limit(form.credit_limit_usd)?;

        let filled = |text: &str| Some(text.trim().to_owned()).filter(|text| !text.is_empty());
        let change = ClientChange {
            name: filled(&form.name),
            api_key: form.api_key,
            credit_limit_usd: form.credit_limit_usd,
            country_code,
            status: filled(&status),
            notes: form.notes,
        };
        let organization_id = self.operator.organization_id;
        db::transaction(async |tx| {
            let old = client_links::lock(tx, organization_id, id).await?;
            let old = old.ok_or_else(|| no_such("client"))?;
            clients::update(tx, id, &change, &self.operator.name).await?;
            match &change.status {
                Some(new) if *new != old => client_link::follow(tx, self.operator, id, new).await,
                _ => Ok(()),
            }
        })
        .await
        .map_err(|error| taken(error, "another client already uses that name or API key"))?;
        self.retail.reload_access().await;
        self.client(id).await
    }

    /// The newest payments of a client.
    pub async fn client_payments(&self, id: i64) -> Result<Vec<Payment>> {
        self.reach_client(id).await?;
        clients::payments(id, PAYMENTS_SHOWN).await
    }

    /// Notes that a client has paid us, and answers with where it stands now.
    pub async fn record_client_payment(&self, id: i64, form: ClientPaymentForm) -> Result<(Payment, ClientAccount)> {
        let amount_usd = abeds_search::round2(form.amount_usd);
        if !(amount_usd > 0.0 && amount_usd < MOST_USD) {
            return Err(input::invalid("amount_usd", "amount_usd must be greater than zero"));
        }
        if form
            .channel
            .as_deref()
            .is_some_and(|channel| !CHANNELS.contains(&channel))
        {
            return Err(input::invalid("channel", "channel must be api or website"));
        }
        self.reach_client(id).await?;
        let payment = NewPayment {
            amount_usd,
            reference: form.reference,
            note: form.note,
            channel: form.channel,
        };
        let payment = db::transaction(async |tx| clients::add_payment(tx, id, &payment, &self.operator.name).await);
        Ok((payment.await?, self.client(id).await?))
    }

    pub(crate) async fn reach_client(&self, id: i64) -> Result<Client> {
        let client = clients::find(self.operator.organization_id, id).await?;
        client.ok_or_else(|| no_such("client"))
    }

    /// Refuses a key that nobody can sign with. A mistake in it would leave the holder of the real one without a client,
    /// and none of their bookings would be taken.
    fn check_key(&self, key: &str) -> Result<()> {
        let key = key.trim();
        let is_known = || {
            self.retail
                .clients
                .as_ref()
                .is_some_and(|clients| clients.find(key).is_some())
        };
        if key.is_empty() || is_known() {
            return Ok(());
        }
        let message = "no API_CLIENTS credential with that key is configured";
        Err(input::invalid("api_key", message))
    }
}

fn check_limit(limit: Option<f64>) -> Result<()> {
    if limit.is_none_or(|limit| (0.0..MOST_USD).contains(&limit)) {
        return Ok(());
    }
    let message = "credit_limit_usd must be zero or more; leave it out for no limit";
    Err(input::invalid("credit_limit_usd", message))
}

fn taken(error: Error, message: impl Into<String>) -> Error {
    if db::is_unique_violation(&error) {
        refused(ApiError::invalid(message))
    } else {
        error
    }
}
