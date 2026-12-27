//! What a deployment serves and what it says about itself. No database is needed: nothing here gets
//! as far as a search.

use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::Duration;

use abeds_auth::portal::Portal;
use abeds_auth::session::SessionKey;
use abeds_auth::{Clients, Modules};
use abeds_booking::BookingService;
use abeds_foundation::seal::Sealer;
use abeds_partner_api::api::{Api, Reflection};
use abeds_partner_api::booking::PARTNER_VIEW;
use abeds_partner_api::content::Contents;
use abeds_partner_api::pb::SearchRequest;
use abeds_partner_api::pb::search_service_client::SearchServiceClient;
use abeds_partner_api::rest::guard::Guard;
use abeds_partner_api::search::{PartnerImages, Searches};
use abeds_partner_api::session::Sessions;
use abeds_search::{SearchService, Settings, Setup};
use abeds_webhooks::{Network, Webhooks};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use jiff::SignedDuration;
use tonic::Code;
use tonic::service::Routes;
use tonic_reflection::pb::v1::ServerReflectionRequest;
use tonic_reflection::pb::v1::server_reflection_client::ServerReflectionClient;
use tonic_reflection::pb::v1::server_reflection_request::MessageRequest;
use tonic_reflection::pb::v1::server_reflection_response::MessageResponse;
use tower::ServiceExt as _;

fn api(modules: &str, reflection: Reflection) -> Api {
    let settings = Settings {
        candidate_cap: 10,
        candidate_lifetime: SignedDuration::ZERO,
        supplier_timeout: Duration::from_secs(1),
        concurrency: NonZeroUsize::MIN,
        stream_window: Duration::ZERO,
        offer_capacity: 10,
        kept_offers: 10,
    };
    let search = Arc::new(SearchService::new(settings, Setup::default()));
    let sealer = Sealer::new("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap();
    Api {
        guard: Arc::new(Guard {
            clients: Arc::new(Clients::new([])),
            portal: Arc::new(Portal::new(SessionKey::new("synthetic-session-secret"), false)),
        }),
        contents: Arc::new(Contents::new(search.amenities(), PartnerImages::default())),
        bookings: Arc::new(BookingService::new(search.clone(), sealer.clone(), PARTNER_VIEW)),
        hooks: Arc::new(Webhooks::new(sealer, Network::public())),
        searches: Arc::new(Searches::new(search)),
        sessions: Sessions(None),
        modules: Modules::parse(modules).unwrap(),
        https: false,
        agencies: None,
        reflection,
    }
}

/// An unsigned search over REST and over gRPC.
async fn search(api: &Api) -> (StatusCode, Code) {
    let request = Request::post("/client/v1/search/by-location").header("host", "api.example");
    let answer = api.rest().oneshot(request.body(Body::empty()).unwrap()).await.unwrap();
    let mut client = SearchServiceClient::new(Routes::from(api.grpc()));
    let refusal = client.search(SearchRequest::default()).await.unwrap_err();
    (answer.status(), refusal.code())
}

async fn services(api: &Api) -> Result<Vec<String>, Code> {
    let mut client = ServerReflectionClient::new(Routes::from(api.grpc()));
    let question = ServerReflectionRequest {
        host: String::new(),
        message_request: Some(MessageRequest::ListServices(String::new())),
    };
    let answers = client.server_reflection_info(tokio_stream::iter([question])).await;
    let mut answers = answers.map_err(|refusal| refusal.code())?.into_inner();
    match answers.message().await.unwrap().unwrap().message_response {
        Some(MessageResponse::ListServicesResponse(list)) => {
            Ok(list.service.into_iter().map(|service| service.name).collect())
        }
        other => panic!("{other:?} is no list of services"),
    }
}

#[tokio::test]
async fn a_module_that_is_not_served_does_not_exist() {
    let everything = api("", Reflection::Open);
    assert_eq!(
        search(&everything).await,
        (StatusCode::UNAUTHORIZED, Code::Unauthenticated)
    );
    assert!(
        services(&everything)
            .await
            .unwrap()
            .contains(&"abeds.v1.SearchService".to_owned())
    );

    let without = api("content", Reflection::Open);
    assert_eq!(search(&without).await, (StatusCode::NOT_FOUND, Code::Unimplemented));
    let names = services(&without).await.unwrap();
    let ours: Vec<&str> = names.iter().filter_map(|name| name.strip_prefix("abeds.v1.")).collect();
    assert_eq!(ours, ["ContentService"]);
}

#[tokio::test]
async fn the_list_of_services_can_be_kept_back() {
    assert_eq!(
        services(&api("", Reflection::SignedIn)).await,
        Err(Code::Unauthenticated)
    );
    assert_eq!(services(&api("", Reflection::Off)).await, Err(Code::Unimplemented));
}
