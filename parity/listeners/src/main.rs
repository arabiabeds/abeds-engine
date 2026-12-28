//! Phase 0, experiment 1: Laravel, REST and gRPC in one process, put together as the application does it. See `run.sh`.

use std::convert::Infallible;
use std::process::ExitCode;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use abeds_partner_api::pb;
use abeds_partner_api::pb::search_service_server::{SearchService, SearchServiceServer};
use abeds_partner_api::server::Listener;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::middleware::from_fn_with_state;
use axum::response::sse::{Event, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use laravel::http::Middleware;
use laravel::routing::Params;
use laravel::{Application, db, task};
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tonic::service::Routes;
use tonic::{Status, async_trait};
use tower::ServiceExt as _;

fn main() -> ExitCode {
    let application: Arc<OnceLock<Application>> = Arc::default();
    let mut builder = Application::configure()
        .with_routing(|routing, _| {
            routing.api(laravel_routes).health("/up");
        })
        .with_middleware(|middleware, _| {
            middleware.prepend(PartnerApi(rest()));
        });
    // `booted` also runs for `migrate` and the other commands, which must not take the port.
    if matches!(std::env::args().nth(1).as_deref(), None | Some("serve")) {
        let application = Arc::clone(&application);
        builder = builder.booted(move |_| async move {
            start(application.get().expect("set before the application runs").clone()).await
        });
    }
    let created = builder.create();
    application.set(created.clone()).expect("set once");
    created.run()
}

/// Serves gRPC. The framework's own server has the rest.
async fn start(application: Application) -> laravel::Result<()> {
    let address = std::env::var("GRPC_ADDRESS").expect("the address is set").parse()?;
    let listener = Listener::bind(address).await?;
    let grpc = grpc()
        .await?
        .into_axum_router()
        .layer(from_fn_with_state(application, in_application));

    // Background work is what the framework waits for on shutdown, and drops at its deadline.
    task::background(async move {
        let served = listener.serve(grpc).await;
        served.map_err(|error| laravel::Error::msg(error.to_string()))
    })
}

/// Gives each request its own application context, as Laravel's kernel does for its requests.
async fn in_application(
    State(application): State<Application>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    application.scope(async move || next.run(request).await).await
}

/// Hands the requests for REST to a router of its own.
struct PartnerApi(axum::Router);

impl Middleware for PartnerApi {
    async fn handle(
        &self,
        request: laravel::http::Request,
        next: laravel::http::Next,
    ) -> laravel::Result<laravel::http::Response> {
        if !request.path().starts_with("/v1/") {
            return Ok(next.run(request).await);
        }
        let answer = self.0.clone().oneshot(request.into_http()).await;
        Ok(laravel::http::Response::new(
            answer.unwrap_or_else(|never| match never {}),
        ))
    }
}

async fn answer() -> laravel::Result<i32> {
    Ok(db::query!("SELECT 41 + 1").scalar::<i32>().await?.unwrap_or_default())
}

/// Which of two running copies answered, for the routing experiment.
fn backend() -> String {
    std::env::var("BACKEND").unwrap_or_default()
}

fn laravel_routes(router: &mut laravel::routing::Router) {
    router.get("/slow/{ms}", async |Params(ms): Params<u64>| {
        tokio::time::sleep(Duration::from_millis(ms)).await;
        "laravel finished"
    });
    router.get("/left/{ms}", async |Params(ms): Params<u64>| {
        let work = abeds_db::to_the_end(async move {
            tokio::time::sleep(Duration::from_millis(ms)).await;
            println!("finished without its client");
        });
        work.await.map(|()| "finished")
    });
    router.get("/db", async || answer().await.map(|answer| answer.to_string()));
}

fn rest() -> axum::Router {
    axum::Router::new()
        .route("/v1/health", get(async || "ok"))
        .route("/v1/who", get(async || backend()))
        .route(
            "/v1/db",
            get(async || answer().await.expect("the query runs").to_string()),
        )
        .route(
            "/v1/slow/{ms}",
            get(async |Path(ms): Path<u64>| {
                tokio::time::sleep(Duration::from_millis(ms)).await;
                "rest finished"
            }),
        )
        .route("/v1/panic", get(async || -> Response { panic!("on purpose") }))
        .route("/v1/echo", post(async |body: Bytes| body.into_response()))
        .route(
            "/v1/events/{count}",
            get(async |Path(count): Path<i32>| {
                Sse::new(ReceiverStream::new(events(count, |revision, answer| {
                    Ok::<_, Infallible>(Event::default().data(format!("{revision} of a stream, db {answer}")))
                })))
            }),
        )
}

async fn grpc() -> laravel::Result<Routes> {
    let (reporter, health) = tonic_health::server::health_reporter();
    reporter.set_serving::<SearchServiceServer<Search>>().await;
    let reflection = tonic_reflection::server::Builder::configure()
        .register_encoded_file_descriptor_set(pb::DESCRIPTOR)
        .register_encoded_file_descriptor_set(tonic_health::pb::FILE_DESCRIPTOR_SET)
        .build_v1()?;
    Ok(Routes::new(health)
        .add_service(reflection)
        .add_service(SearchServiceServer::new(Search)))
}

/// One event every 250 ms. A response body is polled outside the request's context, so the work
/// runs in a task that keeps it.
fn events<T: Send + 'static>(count: i32, event: impl Fn(i32, i32) -> T + Send + Sync + 'static) -> mpsc::Receiver<T> {
    let (sender, receiver) = mpsc::channel(1);
    drop(task::spawn(async move {
        for revision in 1..=count {
            tokio::time::sleep(Duration::from_millis(250)).await;
            let answer = answer().await.expect("the query runs");
            if sender.send(event(revision, answer)).await.is_err() {
                return;
            }
        }
    }));
    receiver
}

struct Search;

#[async_trait]
impl SearchService for Search {
    async fn search(
        &self,
        request: tonic::Request<pb::SearchRequest>,
    ) -> Result<tonic::Response<pb::SearchResponse>, Status> {
        assert_ne!(request.get_ref().destination, "panic", "on purpose");
        let total_matched = answer().await.map_err(|error| Status::internal(error.to_string()))?;
        Ok(tonic::Response::new(pb::SearchResponse {
            status: backend(),
            total_matched,
            ..Default::default()
        }))
    }

    type SearchStreamStream = ReceiverStream<Result<pb::SearchStreamEvent, Status>>;

    async fn search_stream(
        &self,
        request: tonic::Request<pb::SearchRequest>,
    ) -> Result<tonic::Response<Self::SearchStreamStream>, Status> {
        let count = request.get_ref().occupancy;
        let events = events(count, move |revision, _| {
            Ok(pb::SearchStreamEvent {
                revision,
                complete: revision == count,
                ..Default::default()
            })
        });
        Ok(tonic::Response::new(ReceiverStream::new(events)))
    }
}
