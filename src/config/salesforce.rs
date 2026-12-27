//! Salesforce, where our staff works. The variables are the Go service's, but for the switch.
//!
//! Which combinations stop the start is decided in [`services::salesforce`](crate::services::salesforce).

use laravel::config::Section;

/// It has no `Debug`, because it holds keys.
#[derive(Clone, Section)]
pub struct Salesforce {
    /// `on` brings the disputes and support tickets of agencies to our staff. Off here, because the Go service does it
    /// as soon as it can sign in, and comments would arrive twice.
    #[env("RETAIL_CASES", default = "off")]
    pub retail_cases: String,

    #[env("SF_INSTANCE_URL", default = "")]
    pub address: String,

    /// Where our staff opens a Case. Without one it is `address`.
    #[env("SF_LIGHTNING_URL", default = "")]
    pub pages: String,

    /// Where we sign in: `https://test.salesforce.com` for a sandbox, and nothing for the real one.
    #[env("SF_JWT_AUDIENCE", default = "")]
    pub login: String,

    #[env("SF_CLIENT_ID", default = "")]
    pub client_id: String,

    #[env("SF_USERNAME", default = "")]
    pub username: String,

    /// An RSA key in PEM. With it the next two are not needed.
    #[env("SF_PRIVATE_KEY", default = "")]
    pub private_key: String,

    #[env("SF_CLIENT_SECRET", default = "")]
    pub client_secret: String,

    #[env("SF_PASSWORD", default = "")]
    pub password: String,

    #[env("SF_API_VERSION", default = "")]
    pub version: String,

    /// The id of the queue that gets the disputes. Without one Salesforce decides by its own rules.
    #[env("SF_RETAIL_DISPUTE_QUEUE_ID", default = "")]
    pub dispute_queue: String,

    /// The id of the queue that gets the support tickets.
    #[env("SF_RETAIL_SUPPORT_QUEUE_ID", default = "")]
    pub ticket_queue: String,

    /// The name of the queue that settles with suppliers what a failed booking left there.
    #[env("SF_SUPPLIER_INCIDENT_QUEUE", default = "Cancellation_Queue")]
    pub incident_queue: String,

    /// The name of the queue that disputes prices with suppliers.
    #[env("SF_PRICE_DISPUTE_QUEUE", default = "Cancellation_Queue")]
    pub price_dispute_queue: String,
}
