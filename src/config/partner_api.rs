//! The partner API. The variables are the Go service's.

use std::path::PathBuf;

use laravel::config::Section;

#[derive(Clone, Debug, Section)]
pub struct PartnerApi {
    /// On `SERVER_HOST`, like the port of the web server.
    #[env("GRPC_PORT", default = 9090)]
    pub grpc_port: u16,

    /// `false` leaves the port of gRPC alone.
    #[env("GRPC_ENABLED", default = true)]
    pub is_grpc_enabled: bool,

    /// Whether a gRPC client can ask which services there are.
    #[env("GRPC_REFLECTION", default = true)]
    pub has_reflection: bool,

    /// Whether it can do so without a key.
    #[env("GRPC_REFLECTION_ANON", default = true)]
    pub is_reflection_open: bool,

    /// What this deployment serves, such as `search,content`; everything when it is empty.
    #[env("ENABLED_MODULES", default = "")]
    pub modules: String,

    /// How many requests a key may send in a minute, over REST and gRPC together. `0` limits nobody, as the Go
    /// service. What belongs to a booking is neither counted nor refused.
    #[env("PARTNER_REQUESTS_PER_MINUTE", default = 0)]
    pub requests_per_minute: u32,

    /// Refuses a change of a booking that would cost the client money. Without it the preview only
    /// says that it would.
    #[env("BOOKING_CHANGE_GUARD", default = false)]
    pub guards_changes: bool,

    /// Where our operations read what is asked of suppliers by e-mail, separated by commas. Suppliers
    /// answer to the first one.
    #[env("CHANGE_REQUEST_EMAIL", default = "")]
    pub change_request_email: String,

    /// Who is told that a supplier charges more than it had confirmed, separated by commas. Nobody when it is empty;
    /// the back office lists the disputes anyway.
    #[env("PRICE_DISPUTE_EMAIL", default = "")]
    pub price_dispute_email: String,

    /// `on` sends the queued events to the clients' own servers. The Go service sends them unless it is told
    /// `off`; here it has to be asked for, until this service is the one that looks after the bookings.
    #[env("PARTNER_WEBHOOK_DELIVERY", default = "off")]
    pub webhook_delivery: String,

    /// `on` asks the suppliers about creates whose outcome nobody knows, settles changes that wait for a hotel, and
    /// tells Salesforce what our operations have to settle. Off here and on in the Go service for the same reason.
    #[env("BOOKING_RECONCILE", default = "off")]
    pub follow_up: String,
}

/// Whether partners get the photos of hotels from us. It has no `Debug`, because it holds two keys.
#[derive(Clone, Section)]
pub struct Images {
    /// `off`, `serve` or `rewrite`: see [`photos`](crate::services::photos).
    #[env("IMAGE_CDN_MODE", default = "off")]
    mode: String,

    /// The scheme and host of our addresses; `PUBLIC_BASE_URL` when it is empty.
    #[env("IMAGE_CDN_BASE_URL", default = "")]
    base_url: String,

    #[env("PUBLIC_BASE_URL", default = "")]
    pub public_url: String,

    /// Signs them. Empty for a key derived from `SUPPLIER_CREDENTIALS_KEY`.
    #[env("IMAGE_CDN_SIGNING_KEY", default = "")]
    pub signing_key: String,

    #[env("SUPPLIER_CREDENTIALS_KEY")]
    pub credentials_key: Option<String>,

    /// Where the photos are kept that were asked for. The Go service has a folder of its own.
    #[env("IMAGE_CDN_CACHE_DIR", default = "storage/photos")]
    pub folder: PathBuf,

    /// How many megabytes they may take. The ones that nobody has loaded for the longest time go first.
    #[env("IMAGE_CDN_CACHE_MAX_MB", default = 20_480)]
    pub megabytes: u64,
}

impl Images {
    /// The mode as the settings mean it, whatever its letters and spaces.
    pub fn mode(&self) -> String {
        self.mode.trim().to_ascii_lowercase()
    }

    /// What our addresses begin with.
    pub fn base(&self) -> &str {
        match self.base_url.trim() {
            "" => self.public_url.trim(),
            base => base,
        }
    }
}
