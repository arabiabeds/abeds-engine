//! The platform's own settings: who may sign in, and the session log.
//!
//! The variables are the Go service's, so both read one configuration while they run side by side.
//! What a value means and which ones stop the start is decided where it is parsed: `abeds_auth` and
//! [`services`](crate::services).

use std::path::PathBuf;

use laravel::config::Section;

/// Who may sign in. The variables are the Go service's, so both read one configuration.
///
/// It has no `Debug`, because every field holds a secret.
#[derive(Clone, Section)]
pub struct SignIn {
    /// Signs the portal's and the retail site's sessions. Without it every restart signs all out.
    #[env("SESSION_SECRET", default = "")]
    pub session_secret: String,

    /// Partner credentials: `key:secret:mode[:name[:modules[:organization]]]`, split by `;`.
    #[env("API_CLIENTS", default = "")]
    pub api_clients: String,

    /// The first portal users: `name:password[:role[:organization]]`, split by `,`.
    #[env("PORTAL_USERS", default = "")]
    pub portal_users: String,

    /// 32 bytes as base64. Encrypts the supplier credentials, the issued partner keys and the
    /// session log. The server does not start without it.
    #[env("SUPPLIER_CREDENTIALS_KEY")]
    pub credentials_key: Option<String>,
}

/// Where the session log is and how much it keeps.
#[derive(Clone, Section)]
pub struct SessionLog {
    /// `off` keeps no log. The Go service must not write to the same directory.
    #[env("SESSION_LOG_DIR", default = "storage/session-log")]
    pub directory: PathBuf,

    /// How many days a session without a booking is kept. At least one, or the server does not start.
    #[env("SESSION_LOG_RETENTION_DAYS", default = 30)]
    pub retention_days: i64,

    /// How much of one request or answer is kept. The rest is cut off and the entry says so.
    #[env("SESSION_LOG_MAX_BODY_BYTES", default = 4_194_304)]
    pub max_body: usize,
}
