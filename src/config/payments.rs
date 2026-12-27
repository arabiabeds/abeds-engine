//! Who charges cards on the retail site. The variables are the Go service's.
//!
//! Which combinations stop the start is decided in [`services::payments`](crate::services::payments).

use laravel::config::Section;

/// It has no `Debug`, because it holds keys.
#[derive(Clone, Section)]
pub struct Payments {
    /// `checkout` or `stripe`. Without it no card can be used.
    #[env("PAYMENT_GATEWAY", default = "")]
    pub gateway: String,

    #[env("STRIPE_SECRET_KEY", default = "")]
    pub stripe_secret_key: String,

    /// Known to every browser.
    #[env("STRIPE_PUBLISHABLE_KEY", default = "")]
    pub stripe_publishable_key: String,

    /// Without it every notice is refused, and what comes of a card is only learned by asking.
    #[env("STRIPE_WEBHOOK_SECRET", default = "")]
    pub stripe_webhook_secret: String,

    #[env("CHECKOUT_SECRET_KEY", default = "")]
    pub checkout_secret_key: String,

    /// Known to every browser.
    #[env("CHECKOUT_PUBLIC_KEY", default = "")]
    pub checkout_public_key: String,

    /// Which of our accounts at Checkout.com gets the money.
    #[env("CHECKOUT_PROCESSING_CHANNEL_ID", default = "")]
    pub checkout_channel: String,

    #[env("CHECKOUT_WEBHOOK_SECRET", default = "")]
    pub checkout_webhook_secret: String,

    /// `sandbox`, where no money moves and which is meant when it is empty, or `production`.
    #[env("CHECKOUT_ENVIRONMENT", default = "")]
    pub checkout_environment: String,
}
