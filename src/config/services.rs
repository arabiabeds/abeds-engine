//! Outside services that have no settings of their own in the framework.

use laravel::config::Section;

/// Our own gateway to language models, behind the assistant of the retail site. The framework's `ai` settings are for
/// models that are asked directly, which nothing here does. It has no `Debug`, because it holds a key.
#[derive(Clone, Section)]
pub struct AiGateway {
    /// Such as `http://ai-api:8080`. Without it there is no assistant.
    #[env("AI_API_URL", default = "")]
    pub url: String,

    /// Sent with every question. Empty as long as the gateway asks for none.
    #[env("AI_API_KEY", default = "")]
    pub key: String,
}

/// The account that Google's search for places is asked for. It has no `Debug`, because it holds a key.
#[derive(Clone, Section)]
pub struct GooglePlaces {
    /// Empty when nobody may ask Google.
    #[env("GOOGLE_PLACES_API_KEY", default = "")]
    pub key: String,
}

/// Nothing reads this section yet.
#[derive(Debug, Clone, Section)]
pub struct Sentry {
    #[env("SENTRY_DSN")]
    pub dsn: Option<String>,
}
