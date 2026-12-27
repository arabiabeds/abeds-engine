//! Health, counters and exchange rates. They belong to no module, so every deployment has them.

use std::sync::Arc;
use std::time::Duration;

use abeds_auth::Principal;
use abeds_foundation::error::{ApiError, Code};
use abeds_foundation::json::rfc3339;
use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::{MethodRouter, get};
use tokio::time::timeout;

use super::guard::{Caller, Guard};
use super::output::{Failure, answer};
use crate::content;
use crate::search::Searches;
use crate::v1::meta::{FxRates, Health};

/// Monitors look for this name.
const SERVICE: &str = "abeds-partner-api";
/// The version of the API and not of the program.
const VERSION: &str = "1.0.0";

/// How long the database may take to answer before it counts as down.
const PATIENCE: Duration = Duration::from_secs(3);

pub fn routes(searches: Arc<Searches>, guard: &Arc<Guard>) -> Router {
    let open = |route: MethodRouter<Arc<Searches>>| guard.protect(None, route);
    let mut router = Router::new().route("/health", get(health));
    for api in ["/client/v1", "/api/v1"] {
        router = router
            .route(&format!("{api}/health"), get(health))
            .route(&format!("{api}/stats"), open(get(stats)))
            .route(&format!("{api}/fx-rates"), open(get(fx_rates)));
    }
    router.with_state(searches)
}

/// For load balancers and monitors, without a sign-in. It says nothing they could not see anyway.
pub async fn health() -> Response {
    let is_up = matches!(timeout(PATIENCE, abeds_db::ping()).await, Ok(Ok(())));
    let (status, db, health) = if is_up {
        (StatusCode::OK, "up", "healthy")
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, "down", "degraded")
    };
    let health = Health {
        db: db.to_owned(),
        service: SERVICE.to_owned(),
        status: health.to_owned(),
        version: VERSION.to_owned(),
    };
    answer(status, &health)
}

async fn stats(Caller { 0: caller, .. }: Caller) -> Result<Response, Failure> {
    let client_id = match &caller {
        Principal::Portal(_) => None,
        Principal::Partner(_) | Principal::InternalToken(_) => Some(caller.commerce_tenant()),
    };
    Ok(answer(StatusCode::OK, &content::count(client_id.as_deref()).await?))
}

/// The rates every price of ours is converted with, so that a client which converts on its own gets our
/// numbers.
async fn fx_rates(State(searches): State<Arc<Searches>>) -> Result<Response, Failure> {
    let table = searches.service.setup().fx.clone();
    let rates = table.rates();
    if rates.is_empty() {
        tracing::error!("there are no exchange rates");
        let message = "exchange rates are unavailable; check the server logs for details";
        return Err(ApiError::new(Code::Internal, message).into());
    }
    let rates = FxRates {
        base: "USD".to_owned(),
        rates,
        updated_at: table.updated_at.map(rfc3339).unwrap_or_default(),
    };
    Ok(answer(StatusCode::OK, &rates))
}
