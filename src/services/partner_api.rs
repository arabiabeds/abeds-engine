//! The partner API of this server, in the same process and over the same services as the web pages.
//!
//! REST is at the address of the portal (see [`middleware::PartnerApi`](crate::http::middleware::PartnerApi)), gRPC on a
//! port of its own.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use abeds_auth::internal::Operator;
use abeds_auth::portal::{Portal, PortalPrincipal};
use abeds_auth::{Clients, Modules, Principal};
use abeds_booking::BookingService;
use abeds_foundation::error::ApiError;
use abeds_partner_api::agencies::{Agencies, OperatorAction, Subject};
use abeds_partner_api::api::{Api, Reflection};
use abeds_partner_api::content::Contents;
use abeds_partner_api::rest::guard::Guard;
use abeds_partner_api::search::Searches;
use abeds_partner_api::server::Listener;
use abeds_partner_api::session::Sessions;
use abeds_retail::{RetailService, Settlement};
use abeds_search::{Answer, Revision, SearchService};
use abeds_webhooks::Webhooks;
use async_trait::async_trait;
use axum::Router;
use axum::extract::{Request, State};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::Response;
use laravel::Application;
use laravel::config::Section;
use laravel::container::{Inject, singleton};
use serde_json::value::RawValue;

use super::photos;
use super::session_log::SessionLog;
use super::sign_in::serves_https;
use crate::config::partner_api::{Images, PartnerApi};

/// Where gRPC listens, and the work of serving it until the server is told to stop.
pub struct Listening<Serving> {
    pub address: SocketAddr,
    pub serving: Serving,
}

/// The REST side as one router.
pub struct Rest(pub Router);

/// Takes the port of gRPC, so that a taken one stops the start. Nothing listens where gRPC is switched off.
pub async fn listen(
    application: Application,
) -> laravel::Result<Option<Listening<impl Future<Output = laravel::Result<()>> + Send + 'static>>> {
    let config = laravel::config();
    let host: IpAddr = config.server.host.parse()?;
    let config = config.section::<PartnerApi>();
    if !config.is_grpc_enabled {
        return Ok(None);
    }
    let api = laravel::resolve::<Api>().await?;
    let listener = Listener::bind(SocketAddr::new(host, config.grpc_port)).await?;
    let address = listener.address()?;
    let routes = api.grpc().layer(from_fn_with_state(application, in_application));
    let serving = async move {
        let served = listener.serve(routes).await;
        served.map_err(|error| laravel::Error::msg(error.to_string()))
    };
    Ok(Some(Listening { address, serving }))
}

#[singleton]
async fn rest(api: Inject<Api>) -> laravel::Result<Rest> {
    Ok(Rest(api.rest()))
}

#[singleton]
async fn api(config: Section<PartnerApi>) -> laravel::Result<Api> {
    let log = laravel::resolve::<SessionLog>().await?;
    let searches: Arc<Searches> = laravel::resolve::<Searches>().await?.into();
    let hooks = laravel::resolve::<Webhooks>().await?;
    Ok(Api {
        hooks: hooks.into(),
        guard: Arc::new(Guard {
            clients: laravel::resolve::<Clients>().await?.into(),
            portal: laravel::resolve::<Portal>().await?.into(),
        }),
        contents: Arc::new(Contents::new(searches.service.amenities(), searches.images.clone())),
        bookings: laravel::resolve::<BookingService>().await?.into(),
        searches,
        sessions: Sessions(log.0.clone()),
        modules: Modules::clone(&*laravel::resolve::<Modules>().await?),
        https: serves_https(),
        agencies: Some(Arc::new(RetailSite(laravel::resolve::<RetailService>().await?.into()))),
        reflection: match (config.has_reflection, config.is_reflection_open) {
            (false, _) => Reflection::Off,
            (true, false) => Reflection::SignedIn,
            (true, true) => Reflection::Open,
        },
    })
}

/// The searches of the partner API and of the Internal Control API.
#[singleton]
async fn searches(search: Inject<SearchService>, images: Section<Images>) -> laravel::Result<Searches> {
    Ok(Searches {
        images: photos::for_partners(&images)?,
        ..Searches::new(search.into())
    })
}

/// The products of this deployment.
#[singleton]
async fn modules(config: Section<PartnerApi>) -> laravel::Result<Modules> {
    Ok(Modules::parse(&config.modules)?)
}

/// The retail site as the partner API sees it.
struct RetailSite(Arc<RetailService>);

#[async_trait]
impl Agencies for RetailSite {
    async fn follow(&self, cancellation: OperatorAction) -> Option<&'static str> {
        let settlement = self.0.follow_operator(cancellation).await;
        settlement.map(Settlement::as_str)
    }

    async fn subject(&self, operator: &PortalPrincipal, named: &str) -> Result<Subject, ApiError> {
        let operator = Operator::of(Principal::Portal(operator.clone()))?;
        self.0.desk(&operator).subject(named).await.map_err(as_refusal)
    }

    async fn seen_by(
        &self,
        operator: &PortalPrincipal,
        subject: &Subject,
        found: &Arc<Revision>,
        answer: &Answer<'_>,
    ) -> Result<Box<RawValue>, ApiError> {
        let operator = Operator::of(Principal::Portal(operator.clone()))?;
        let desk = self.0.desk(&operator);
        desk.seen_by(subject, found, answer).await.map_err(as_refusal)
    }
}

/// What the caller is told. A fault on our side is only for the log.
fn as_refusal(error: laravel::Error) -> ApiError {
    if let Some(refusal) = error.downcast_ref::<ApiError>() {
        return refusal.clone();
    }
    tracing::error!(%error, "a search as somebody else failed");
    ApiError::internal()
}

/// Gives each request its own application context, as the framework does for the requests it serves
/// itself. Without it no query runs.
async fn in_application(State(application): State<Application>, request: Request, next: Next) -> Response {
    application.scope(async move || next.run(request).await).await
}
